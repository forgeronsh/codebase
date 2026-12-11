//! `codebase commit-msg FILE`: commitlint's verdict on the commit message in FILE, as git's
//! commit-msg hook gives it, mapped into Codebase's result by `codebase-conventional`.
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

use std::fs::{self, DirBuilder, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_conventional::{
    CONFIG, CONFIG_FILE, EXECUTABLE, FORMATTER, FORMATTER_FILE, NoVerdict, arguments, verdict,
};
use codebase_core::config::{CONFIG_FILE as CODEBASE_CONFIG, Config, FOLDER, Limits};
use codebase_core::output::Status;

use crate::lint::stderr_excerpt;
use crate::repository::{self, LoadError};
use crate::runner::{self, RunError};

/// The exit code when commitlint refuses the message.
const REFUSED: u8 = 1;

/// The exit code when there is no verdict.
const NO_VERDICT: u8 = 2;

/// The most bytes of a message the command reads: a message is text a person wrote.
const MESSAGE_LIMIT: usize = 1024 * 1024;

const USAGE: &str = "usage: codebase commit-msg FILE";

/// Runs the command with the arguments after its name.
pub fn run(args: &[String]) -> ExitCode {
    let [file] = args else {
        eprintln!("codebase: {USAGE}");
        return ExitCode::from(NO_VERDICT);
    };
    if file.starts_with('-') {
        eprintln!("codebase: unknown option `{file}`: {USAGE}");
        return ExitCode::from(NO_VERDICT);
    }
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

/// commitlint's verdict on the message in `file`, or why there is none.
fn check(file: &Path) -> Result<codebase_conventional::Verdict, String> {
    let cwd = std::env::current_dir()
        .map_err(|error| format!("the current folder cannot be read: {error}"))?;
    let limits = limits(&cwd)?;
    let message = std::path::absolute(file)
        .map_err(|error| format!("{} cannot be read: {error}", file.display()))?;
    read_message(&message)?;
    let program = find_commitlint(&cwd);
    let supplied = Supplied::write()
        .map_err(|error| format!("the configuration for commitlint cannot be written: {error}"))?;
    let mut command = Command::new(&program);
    command
        .args(arguments(&supplied.config, &supplied.formatter, &message))
        .current_dir(&cwd);
    let finished = runner::run(
        command,
        runner::Limits {
            timeout: limits.timeout(),
            output_bytes: usize::try_from(limits.output_bytes()).unwrap_or(usize::MAX),
        },
    )
    .map_err(|error| match error {
        RunError::Start(source) if source.kind() == io::ErrorKind::NotFound => format!(
            "`{}` cannot be found: install commitlint in the repository (`package.json`, with \
             @commitlint/config-conventional) or put it on the PATH",
            program.display()
        ),
        RunError::Start(source) => {
            format!("`{}` cannot be started: {source}", program.display())
        }
        RunError::TimedOut { exited } => format!(
            "commitlint {}; it was stopped: raise `limits.timeout_seconds` in {}/{CODEBASE_CONFIG} \
             if it needs longer",
            if exited {
                format!(
                    "exited, but a process it started kept its output open past the timeout of \
                     {} s",
                    limits.timeout_seconds()
                )
            } else {
                format!(
                    "did not end within the timeout of {} s",
                    limits.timeout_seconds()
                )
            },
            FOLDER
        ),
        RunError::OutputLimit => format!(
            "commitlint printed more than the output limit of {} MiB on stdout; it was stopped: \
             raise `limits.output_mib` in {FOLDER}/{CODEBASE_CONFIG}",
            limits.output_mib()
        ),
        RunError::Io(source) => format!("commitlint cannot be followed: {source}"),
    })?;
    let status = finished.code.map_or(Status::Killed, Status::Exited);
    verdict(status, &finished.stdout).map_err(|error| {
        let excerpt = match error {
            // commitlint says why on stderr when it cannot do its work.
            NoVerdict::Output(_) => stderr_excerpt(&finished.stderr),
            NoVerdict::NothingLinted | NoVerdict::TooMany(_) => String::new(),
        };
        format!("{error}{excerpt}")
    })
}

/// Reads the message, only to know that it is text commitlint can be given: commitlint reads the
/// file itself, so that it applies git's rules for comments to it.
fn read_message(path: &Path) -> Result<(), String> {
    let cannot =
        |error: &dyn std::fmt::Display| format!("{} cannot be read: {error}", path.display());
    let file = File::open(path).map_err(|error| cannot(&error))?;
    let read = runner::read_bounded(file, MESSAGE_LIMIT).map_err(|error| cannot(&error))?;
    if read.over {
        return Err(format!(
            "{} is larger than {} KiB: it is not a commit message",
            path.display(),
            MESSAGE_LIMIT / 1024
        ));
    }
    std::str::from_utf8(&read.bytes).map_err(|error| {
        format!(
            "{} is not UTF-8 (at byte {})",
            path.display(),
            error.valid_up_to()
        )
    })?;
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
/// repository never chose.
fn find_commitlint(cwd: &Path) -> PathBuf {
    let mut inside = true;
    let local = cwd
        .ancestors()
        .take_while(move |folder| {
            let within = inside;
            inside = !folder.join(".git").exists();
            within
        })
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
