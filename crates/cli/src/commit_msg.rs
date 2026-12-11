//! `codebase commit-msg FILE`: commitlint's verdict on the commit message in FILE, as git's
//! commit-msg hook gives it, mapped into Codebase's result by `codebase-conventional`; and
//! `codebase commit-msg --range BASE..HEAD`: the same, for the message of every commit of a
//! range, as CI needs on a pull request.
//!
//! This is an adapter, not a checker (decision CB-178): it runs commitlint and tells what
//! commitlint says. Codebase gives commitlint its own configuration and a formatter that prints
//! the report as JSON, in files it writes to a folder of its own for the run, and names them with
//! `--config`, so that the configuration of the repository is never read. commitlint itself is
//! the one the repository installed (`node_modules/.bin/commitlint`, looked for from the current
//! folder up) or else the one on the `PATH`; Codebase installs nothing (decision CB-73).
//!
//! Exit codes: 0 when commitlint accepts the message, 1 when it refuses it, 2 when there is no
//! verdict: the file cannot be read or is not text, commitlint cannot be found or started, passed
//! the timeout or the output limit of `[limits]` (the repository's `.codebase/config.toml`, else
//! the defaults), did not end with 0 or 1, printed what cannot be read in full, or linted no
//! message. The invariant: a message whose verdict cannot be obtained or read is never accepted.
//! With a verdict, stdout is empty and the rules are on stderr; with none, stdout is empty and
//! the reason is on stderr.
//!
//! A range is checked with one commitlint run per commit, oldest first, each given the message of
//! the commit as `FILE` would be (decision of CB-87): the verdict of a run is then about one
//! message, whose commit is known, and the rule of the file form holds for each. commitlint's own
//! `--from` and `--to` would start Node once, but its report names no commit, so a finding would
//! be matched to a commit by position, and a report that lost one message would shift every name
//! after it. Merge commits are not listed (`git rev-list --no-merges`). The range gives 1 when any
//! commit is refused, else 2 when any has no verdict, else 0, and names every commit that has
//! something to say by its short hash. A failure that every run would share (commitlint cannot be
//! found or started, a limit passed) stops the range at that commit, and says so: no commit is
//! accepted unchecked.

use std::fs::{self, DirBuilder, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_conventional::{
    CONFIG, CONFIG_FILE, Checked, EXECUTABLE, FORMATTER, FORMATTER_FILE, NoVerdict, RangeOutcome,
    Verdict, arguments, range_outcome, range_report, verdict,
};
use codebase_core::config::{CONFIG_FILE as CODEBASE_CONFIG, Config, FOLDER, Limits};
use codebase_core::output::Status;

use codebase_runtime::repository::{self, GIT_LOCATION, GIT_NO_PROGRAM, LoadError};
use codebase_runtime::runner::{self, RunError};
use codebase_runtime::stderr::stderr_excerpt;

/// The exit code when commitlint refuses the message.
const REFUSED: u8 = 1;

/// The exit code when there is no verdict.
const NO_VERDICT: u8 = 2;

/// The most bytes of a message the command reads: a message is text a person wrote.
const MESSAGE_LIMIT: usize = 1024 * 1024;

const USAGE: &str = "usage: codebase commit-msg FILE, or codebase commit-msg --range BASE..HEAD";

/// Runs the command with the arguments after its name.
pub fn run(args: &[String]) -> ExitCode {
    match args {
        [option, range] if option == "--range" => run_range(range),
        [file] if !file.starts_with('-') => run_file(file),
        [option] if option.starts_with('-') && option != "--range" => {
            eprintln!("codebase: unknown option `{option}`: {USAGE}");
            ExitCode::from(NO_VERDICT)
        }
        _ => {
            eprintln!("codebase: {USAGE}");
            ExitCode::from(NO_VERDICT)
        }
    }
}

fn run_file(file: &str) -> ExitCode {
    match check(Path::new(file)) {
        Ok(verdict) => {
            eprint!("{}", verdict.report());
            if verdict.is_accepted() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(REFUSED)
            }
        }
        Err(reason) => {
            eprintln!("codebase: no verdict on the commit message: {reason}");
            ExitCode::from(NO_VERDICT)
        }
    }
}

fn run_range(range: &str) -> ExitCode {
    match check_range(range) {
        Ok(Some(checked)) => {
            eprint!("{}", range_report(&checked));
            match range_outcome(&checked) {
                RangeOutcome::Accepted => ExitCode::SUCCESS,
                RangeOutcome::Refused => ExitCode::from(REFUSED),
                RangeOutcome::NoVerdict => ExitCode::from(NO_VERDICT),
            }
        }
        Ok(None) => {
            eprintln!("codebase: no commit to check in {range}");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("codebase: no verdict on the commits of {range}: {reason}");
            ExitCode::from(NO_VERDICT)
        }
    }
}

/// commitlint's verdict on the message in `file`, or why there is none.
fn check(file: &Path) -> Result<Verdict, String> {
    let cwd = std::env::current_dir()
        .map_err(|error| format!("the current folder cannot be read: {error}"))?;
    let limits = limits(&cwd)?;
    let message = std::path::absolute(file)
        .map_err(|error| format!("{} cannot be read: {error}", file.display()))?;
    read_message(&message, &message.display().to_string())?;
    let tool = Tool::new(cwd, limits)?;
    tool.verdict(&message).map_err(Failure::into_reason)
}

/// The commits of `range` with commitlint's verdict on each message, oldest first; `None` when
/// the range holds no commit to check. A range that cannot be listed is an error.
fn check_range(range: &str) -> Result<Option<Vec<Checked>>, String> {
    let (before, after) = range
        .split_once("..")
        .ok_or_else(|| format!("{range:?} is not a range: {USAGE}"))?;
    if before.is_empty() || after.trim_start_matches('.').is_empty() {
        return Err(format!("{range:?} is not a range: {USAGE}"));
    }
    let cwd = std::env::current_dir()
        .map_err(|error| format!("the current folder cannot be read: {error}"))?;
    let limits = limits(&cwd)?;
    let commits = list_commits(&cwd, range, limits)?;
    if commits.is_empty() {
        return Ok(None);
    }
    let tool = Tool::new(cwd, limits)?;
    let message = tool.supplied.folder.join("message");
    let mut checked = Vec::with_capacity(commits.len());
    for (position, commit) in commits.iter().enumerate() {
        let (name, result) = match commit_message(&tool, commit, &message) {
            Ok(name) => {
                let result = tool.verdict(&message);
                (name, result)
            }
            Err((name, reason)) => (name, Err(Failure::Message(reason))),
        };
        match result {
            Ok(verdict) => checked.push(Checked {
                commit: name,
                result: Ok(verdict),
            }),
            Err(Failure::Message(reason)) => checked.push(Checked {
                commit: name,
                result: Err(reason),
            }),
            Err(Failure::Tool(reason)) => {
                let left = commits.len() - position - 1;
                checked.push(Checked {
                    commit: name,
                    result: Err(format!(
                        "{reason}; the range stops here, {left} later {} not checked",
                        if left == 1 {
                            "commit is"
                        } else {
                            "commits are"
                        }
                    )),
                });
                break;
            }
        }
    }
    Ok(Some(checked))
}

/// The full hashes of the commits of `range` that are not merges, oldest first.
fn list_commits(cwd: &Path, range: &str, limits: Limits) -> Result<Vec<String>, String> {
    let mut command = Command::new("git");
    command
        .args(GIT_NO_PROGRAM)
        .args(["rev-list", "--no-merges", "--reverse", "--end-of-options"])
        .arg(range)
        .current_dir(cwd);
    for name in GIT_LOCATION {
        command.env_remove(name);
    }
    let finished = git(command, limits, "git rev-list")?;
    if finished.code != Some(0) {
        return Err(format!(
            "git cannot list {range}{}",
            stderr_excerpt(&finished.stderr)
        ));
    }
    let text = String::from_utf8(finished.stdout)
        .map_err(|_| "git rev-list printed what is not text".to_owned())?;
    text.lines()
        .map(|line| {
            if (40..=64).contains(&line.len()) && line.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                Ok(line.to_owned())
            } else {
                Err(format!("git rev-list printed `{line}`, which is no commit"))
            }
        })
        .collect()
}

/// Writes the message of `commit` to `file`, after checking it is text commitlint can be given.
/// Gives the commit's short hash, which names it in the report, or, when git cannot say it, the
/// full hash with the reason.
fn commit_message(tool: &Tool, commit: &str, file: &Path) -> Result<String, (String, String)> {
    let fail = |reason: String| (commit.to_owned(), reason);
    let mut command = Command::new("git");
    command
        .args(GIT_NO_PROGRAM)
        .args([
            "log",
            "-1",
            "--no-show-signature",
            "--encoding=UTF-8",
            "--pretty=format:%h%n%B",
            "--end-of-options",
        ])
        .arg(commit)
        .current_dir(&tool.cwd);
    for name in GIT_LOCATION {
        command.env_remove(name);
    }
    let finished = git(command, tool.limits, "git log").map_err(&fail)?;
    if finished.code != Some(0) {
        return Err(fail(format!(
            "git cannot read the commit{}",
            stderr_excerpt(&finished.stderr)
        )));
    }
    let split = finished.stdout.iter().position(|byte| *byte == b'\n');
    let (head, body) = finished
        .stdout
        .split_at(split.map_or(finished.stdout.len(), |at| at + 1));
    let short = std::str::from_utf8(head)
        .ok()
        .map(str::trim_end)
        .filter(|short| {
            (4..=64).contains(&short.len()) && short.bytes().all(|b| b.is_ascii_hexdigit())
        })
        .ok_or_else(|| fail("git printed no short hash for the commit".to_owned()))?
        .to_owned();
    let name = |reason: String| (short.clone(), reason);
    fs::write(file, body).map_err(|error| {
        name(format!(
            "the message cannot be written for commitlint: {error}"
        ))
    })?;
    read_message(file, "the message of the commit").map_err(name)?;
    Ok(short)
}

/// Runs git, within the limits of a run.
fn git(command: Command, limits: Limits, what: &str) -> Result<runner::Finished, String> {
    runner::run(
        command,
        runner::Limits {
            timeout: limits.timeout(),
            output_bytes: usize::try_from(limits.output_bytes()).unwrap_or(usize::MAX),
        },
    )
    .map_err(|error| match error {
        RunError::Start(source) if source.kind() == io::ErrorKind::NotFound => {
            "git cannot be found: a range is listed by git".to_owned()
        }
        error @ (RunError::Start(_)
        | RunError::TimedOut { .. }
        | RunError::OutputLimit
        | RunError::Io(_)
        | RunError::Interrupted) => format!("{what}: {error}"),
    })
}

/// Why a message has no verdict: of that message alone, or of the run of commitlint, which every
/// message would share.
enum Failure {
    Message(String),
    Tool(String),
}

impl Failure {
    fn into_reason(self) -> String {
        match self {
            Self::Message(reason) | Self::Tool(reason) => reason,
        }
    }
}

/// commitlint as this run uses it: where it is, the files it is given, where it runs, within
/// what limits.
struct Tool {
    program: PathBuf,
    supplied: Supplied,
    cwd: PathBuf,
    limits: Limits,
}

impl Tool {
    fn new(cwd: PathBuf, limits: Limits) -> Result<Self, String> {
        let program = find_commitlint(&cwd);
        let supplied = Supplied::write().map_err(|error| {
            format!("the configuration for commitlint cannot be written: {error}")
        })?;
        Ok(Self {
            program,
            supplied,
            cwd,
            limits,
        })
    }

    /// commitlint's verdict on the message in `message`, an absolute path.
    fn verdict(&self, message: &Path) -> Result<Verdict, Failure> {
        let program = &self.program;
        let limits = self.limits;
        let mut command = Command::new(program);
        command
            .args(arguments(
                &self.supplied.config,
                &self.supplied.formatter,
                message,
            ))
            .current_dir(&self.cwd);
        let finished = runner::run(
            command,
            runner::Limits {
                timeout: limits.timeout(),
                output_bytes: usize::try_from(limits.output_bytes()).unwrap_or(usize::MAX),
            },
        )
        .map_err(|error| {
            Failure::Tool(match error {
                RunError::Start(source) if source.kind() == io::ErrorKind::NotFound => format!(
                    "`{}` cannot be found: install commitlint in the repository (`package.json`, \
                     with @commitlint/config-conventional) or put it on the PATH",
                    program.display()
                ),
                RunError::Start(source) => {
                    format!("`{}` cannot be started: {source}", program.display())
                }
                RunError::TimedOut { exited } => format!(
                    "commitlint {}; it was stopped: raise `limits.timeout_seconds` in \
                     {FOLDER}/{CODEBASE_CONFIG} if it needs longer",
                    if exited {
                        format!(
                            "exited, but a process it started kept its output open past the \
                             timeout of {} s",
                            limits.timeout_seconds()
                        )
                    } else {
                        format!(
                            "did not end within the timeout of {} s",
                            limits.timeout_seconds()
                        )
                    }
                ),
                RunError::OutputLimit => format!(
                    "commitlint printed more than the output limit of {} MiB on stdout; it was \
                     stopped: raise `limits.output_mib` in {FOLDER}/{CODEBASE_CONFIG}",
                    limits.output_mib()
                ),
                RunError::Io(source) => format!("commitlint cannot be followed: {source}"),
                RunError::Interrupted => {
                    "commitlint was stopped: Codebase was interrupted".to_owned()
                }
            })
        })?;
        let status = finished.code.map_or(Status::Killed, Status::Exited);
        verdict(status, &finished.stdout).map_err(|error| {
            let excerpt = match error {
                // commitlint says why on stderr when it cannot do its work.
                NoVerdict::Output(_) => stderr_excerpt(&finished.stderr),
                NoVerdict::NothingLinted | NoVerdict::TooMany(_) => String::new(),
            };
            Failure::Message(format!("{error}{excerpt}"))
        })
    }
}

/// Reads the message, only to know that it is text commitlint can be given: commitlint reads the
/// file itself, so that it applies git's rules for comments to it.
fn read_message(path: &Path, name: &str) -> Result<(), String> {
    let cannot = |error: &dyn std::fmt::Display| format!("{name} cannot be read: {error}");
    let file = File::open(path).map_err(|error| cannot(&error))?;
    let read = runner::read_bounded(file, MESSAGE_LIMIT).map_err(|error| cannot(&error))?;
    if read.over {
        return Err(format!(
            "{name} is larger than {} KiB: it is not a commit message",
            MESSAGE_LIMIT / 1024
        ));
    }
    std::str::from_utf8(&read.bytes)
        .map_err(|error| format!("{name} is not UTF-8 (at byte {})", error.valid_up_to()))?;
    Ok(())
}

/// The limits of a run: the repository's `[limits]`, or the defaults when it has none. A
/// configuration that cannot be read is an error, never a silent default.
fn limits(cwd: &Path) -> Result<Limits, String> {
    let root = match repository::find_root(cwd) {
        Ok(root) => root,
        Err(LoadError::NoFolder { .. }) => return Ok(Limits::default()),
        Err(error) => return Err(error.to_string()),
    };
    let path = root.join(FOLDER).join(CODEBASE_CONFIG);
    if !path.is_file() {
        return Ok(Limits::default());
    }
    let source = fs::read_to_string(&path)
        .map_err(|error| format!("{} cannot be read: {error}", path.display()))?;
    Config::parse(&source)
        .map(|config| config.limits())
        .map_err(|error| match error.line() {
            Some(line) => format!("{}, line {line}: {}", path.display(), error.message()),
            None => format!("{}: {}", path.display(), error.message()),
        })
}

/// The file names commitlint has: npm installs it as a `.cmd` on Windows, and a program may also
/// be an `.exe`. Windows does not look for the first on its own, so each is tried by name.
#[cfg(windows)]
const FILE_NAMES: [&str; 2] = ["commitlint.cmd", "commitlint.exe"];
#[cfg(not(windows))]
const FILE_NAMES: [&str; 1] = [EXECUTABLE];

/// The commitlint of the repository, from `node_modules/.bin` of the current folder or the
/// nearest folder above it that has one, up to the top level of the repository (the folder that
/// holds `.git`) and no further; else the first on the `PATH`; else the bare name, which the run
/// then reports as not found. One installed above the repository, in a checkout that holds it or
/// in a parent folder, is not the repository's own: it would be a tool, and a version, that the
/// repository never chose. With no `.git` above the current folder, only that folder is searched.
fn find_commitlint(cwd: &Path) -> PathBuf {
    // From the current folder up to the one that holds `.git`, itself included. With no `.git`
    // on the way (no repository, a hook with a bare `GIT_DIR`), nothing says where the
    // repository ends, so only the current folder is searched: never a parent.
    let mut folders: Vec<&Path> = Vec::new();
    let mut bounded = false;
    for folder in cwd.ancestors() {
        folders.push(folder);
        if folder.join(".git").exists() {
            bounded = true;
            break;
        }
    }
    folders.truncate(if bounded { folders.len() } else { 1 });
    let local = folders
        .into_iter()
        .map(|folder| folder.join("node_modules").join(".bin"));
    let on_path = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default();
    local
        .chain(on_path)
        .flat_map(|folder| FILE_NAMES.map(|name| folder.join(name)))
        .find(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(EXECUTABLE))
}

/// The configuration and the formatter Codebase gives commitlint, in a folder made for the run
/// and removed with it.
struct Supplied {
    folder: PathBuf,
    config: PathBuf,
    formatter: PathBuf,
}

impl Supplied {
    fn write() -> io::Result<Self> {
        let folder = make_folder()?;
        let supplied = Self {
            config: folder.join(CONFIG_FILE),
            formatter: folder.join(FORMATTER_FILE),
            folder,
        };
        // On an error, `supplied` is dropped and the folder goes.
        fs::write(&supplied.config, CONFIG)?;
        fs::write(&supplied.formatter, FORMATTER)?;
        Ok(supplied)
    }
}

impl Drop for Supplied {
    fn drop(&mut self) {
        if fs::remove_dir_all(&self.folder).is_err() {
            // A folder that cannot be removed is left to the system's cleaning of its temporary files.
        }
    }
}

/// A new folder in the temporary folder, private to the user. `create` fails on a name that
/// exists, a link included, so no folder made by another is ever used.
fn make_folder() -> io::Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let mut last = None;
    for attempt in 0..16_u32 {
        let folder = std::env::temp_dir().join(format!(
            "codebase-commitlint-{}-{nanos:x}-{attempt}",
            std::process::id()
        ));
        let mut builder = DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&folder) {
            Ok(()) => return Ok(folder),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => last = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("no name for a folder was free")))
}
