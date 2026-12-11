//! `codebase secrets --staged`: runs a secret scanner on the staged files, the content of the
//! index and not the working tree, and shows each finding by rule, file and line.
//!
//! The scanner and what it is told live in `codebase-secrets`; this module is the wiring: it
//! lists the staged files with git, writes the configuration Codebase gives the scanner in a
//! folder of its own that no repository chose, runs the scanner through the runner with the
//! limits of a provider, reads its report with the core, and prints a result.
//!
//! No output of this command holds a secret's value or a hash of it, whatever the scanner prints:
//! the core's reader of the report never reads the fields that hold it, a finding says a rule,
//! a staged file and a line in a sentence of Codebase's own, the source of a finding is never
//! shown, and what the scanner printed on stderr is never repeated, since a scanner that fails
//! may print what it was reading.
//!
//! Exit codes: 0 when nothing was found, 1 when a secret was found, 2 when Codebase could not
//! give the result: a usage error, a folder that is not a git repository, a scanner that cannot
//! be found or started, does not end with 0 or 1, passes a limit or prints a report that cannot
//! be read in full or names a file that is not staged. With no result, stdout is empty and the
//! error is on stderr, even with `--json`.
//!
//! The index is the one git gives the process: inside a git hook, the environment names the
//! index the commit will take, which is the one to scan. Git gives it as a path relative to the
//! work tree at a plain `git commit` (`GIT_INDEX_FILE=.git/index`), and the scanner runs git in
//! the git directory, where that path leads nowhere: the index would be read as empty and the
//! scan would end with "no findings". So the variables that locate the repository are made
//! absolute, from the folder the command started in, before any program is run with them.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use codebase_core::config::{CONFIG_FILE, Config, FOLDER, Limits};
use codebase_core::diagnostics::json::to_json;
use codebase_core::diagnostics::report::Report;
use codebase_core::diagnostics::terminal::{self, ColorChoice, ColorEnv, Mode, Style};
use codebase_core::output::{self, Status};
use codebase_secrets::{CONFIGURATION, CONFIGURATION_FILE, IGNORE_FILE, Scan};

use crate::repository::GIT_LOCATION;
use crate::runner::{self, RunError};

/// The exit code when Codebase could not give a result.
const NO_RESULT: u8 = 2;

/// What git is run with so that it starts no program the repository chose (see
/// `repository.rs`): no pager, no fsmonitor hook.
const GIT_NO_PROGRAM: [&str; 3] = ["--no-pager", "-c", "core.fsmonitor="];

/// Why `codebase secrets` gives no result.
#[derive(Debug, thiserror::Error)]
enum SecretsError {
    #[error(
        "{}: run `codebase secrets --staged` for the files staged for the next commit, or add \
         `--json` for an agent",
        .0
    )]
    Usage(String),
    #[error("the current folder cannot be read: {0}")]
    CurrentDir(std::io::Error),
    #[error("the staged files cannot be listed with git: {0}")]
    Git(String),
    #[error("{}: {problem}", .path.display())]
    Config { path: PathBuf, problem: String },
    #[error("the configuration of the scanner cannot be written in {}: {source}", .folder.display())]
    Configuration {
        folder: PathBuf,
        source: std::io::Error,
    },
    #[error(transparent)]
    Scan(#[from] codebase_secrets::ScanError),
    /// The scanner gave no result. Its stderr is not repeated.
    #[error("{provider}: `{command}` {message}")]
    Scanner {
        provider: String,
        command: String,
        message: String,
    },
    #[error("the result cannot be written as JSON: {0}")]
    Json(String),
}

/// The variables that locate the repository or its index, as the environment has them, each
/// made absolute from `start`, the folder the command started in: where git was started with a
/// relative path, every program run in another folder would otherwise look in the wrong place.
type Locations = Vec<(&'static str, PathBuf)>;

fn locations(start: &Path) -> Locations {
    GIT_LOCATION
        .into_iter()
        .filter_map(|name| {
            let value = std::env::var_os(name)?;
            Some((name, start.join(value)))
        })
        .collect()
}

/// Where the repository is, for the scanner. It runs git in the git directory `source` (so that no
/// `.gitleaksignore` of the work tree is read), with the pathspec `.`: once git knows a work tree,
/// that pathspec is the git directory's place in it and holds no staged file, and the diff is
/// empty. So the work tree git is told is the git directory itself, which makes `.` the whole
/// index, whatever the caller's `GIT_WORK_TREE`, `core.worktree` or `git --work-tree` say (an
/// environment variable wins over the configuration). The git directory is named too, and the
/// index and the other variables stay as the caller gave them, absolute.
fn scanner_places<'a>(
    places: &'a Locations,
    source: &'a Path,
) -> impl Iterator<Item = (&'a str, &'a Path)> {
    places
        .iter()
        .filter(|(name, _)| !matches!(*name, "GIT_DIR" | "GIT_WORK_TREE"))
        .map(|(name, path)| (*name, path.as_path()))
        .chain([("GIT_DIR", source), ("GIT_WORK_TREE", source)])
}

/// Runs `codebase secrets` with the arguments after `secrets`.
pub fn run(args: &[String]) -> ExitCode {
    match secrets(args) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("codebase: secrets: {error}");
            ExitCode::from(NO_RESULT)
        }
    }
}

fn secrets(args: &[String]) -> Result<u8, SecretsError> {
    let json = parse(args)?;
    let started = Instant::now();
    let start = std::env::current_dir().map_err(SecretsError::CurrentDir)?;
    let places = locations(&start);
    let root = toplevel(&start, &places)?;
    let staged = staged_files(&root, &places)?;
    let limits = limits(&root)?;
    let diagnostics = if staged.is_empty() {
        // Nothing to look at: the scanner is not run.
        Vec::new()
    } else {
        scan(&root, &places, &staged, limits)?
    };
    let report = Report::new(env!("CARGO_PKG_VERSION"), diagnostics)
        .files_checked(u32::try_from(staged.len()).unwrap_or(u32::MAX))
        .duration_ms(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
    let code = report.exit_code();
    if json {
        let document = to_json(&report).map_err(|error| SecretsError::Json(error.to_string()))?;
        println!("{document}");
    } else {
        // No source is given to the result: the text of a staged file may hold the secret, and
        // an excerpt would show it.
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

/// The options: only the staged scope for now, and `--json`.
fn parse(args: &[String]) -> Result<bool, SecretsError> {
    let mut json = false;
    let mut staged = false;
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            "--staged" => staged = true,
            other => {
                return Err(SecretsError::Usage(format!("unknown option `{other}`")));
            }
        }
    }
    if !staged {
        return Err(SecretsError::Usage(
            "no scope given: the staged files are the only scope so far".to_owned(),
        ));
    }
    Ok(json)
}

fn git(root: &Path, places: &Locations, args: &[&str]) -> Result<Vec<u8>, SecretsError> {
    let output = Command::new("git")
        .args(GIT_NO_PROGRAM)
        .args(args)
        .envs(places.iter().map(|(name, path)| (name, path)))
        .current_dir(root)
        .output()
        .map_err(|error| SecretsError::Git(format!("git cannot be run: {error}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(SecretsError::Git(
            stderr.lines().next().unwrap_or("git failed").to_owned(),
        ));
    }
    Ok(output.stdout)
}

/// The root of the repository `start` is in.
fn toplevel(start: &Path, places: &Locations) -> Result<PathBuf, SecretsError> {
    let printed = git(start, places, &["rev-parse", "--show-toplevel"])?;
    let text = String::from_utf8_lossy(&printed);
    let line = text.trim_end_matches(['\n', '\r']);
    if line.is_empty() {
        return Err(SecretsError::Git(
            "this folder is not in a work tree, so nothing is staged".to_owned(),
        ));
    }
    Ok(PathBuf::from(line))
}

/// The git directory of the repository, absolute: the folder the scanner is told to scan, since
/// it reads a `.gitleaksignore` in the folder it scans and a repository's is in the work tree.
fn git_directory(root: &Path, places: &Locations) -> Result<PathBuf, SecretsError> {
    let printed = git(root, places, &["rev-parse", "--absolute-git-dir"])?;
    let text = String::from_utf8_lossy(&printed);
    let line = text.trim_end_matches(['\n', '\r']);
    if line.is_empty() {
        return Err(SecretsError::Git(
            "the git directory of this repository cannot be found".to_owned(),
        ));
    }
    Ok(PathBuf::from(line))
}

/// The files staged for the next commit that still exist in the index, relative to the root with
/// `/` between folders: what `git diff --cached` lists, without the files it deletes.
fn staged_files(root: &Path, places: &Locations) -> Result<Vec<String>, SecretsError> {
    let printed = git(
        root,
        places,
        &["diff", "--cached", "--name-only", "-z", "--diff-filter=d"],
    )?;
    let mut files: Vec<String> = printed
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect();
    files.sort();
    files.dedup();
    Ok(files)
}

/// The limits of a provider: those of the repository's configuration when it has one, else the
/// defaults. The scanner is not an adapter of the repository, so nothing else of `.codebase` is
/// read.
fn limits(root: &Path) -> Result<Limits, SecretsError> {
    let path = root.join(FOLDER).join(CONFIG_FILE);
    if !path.is_file() {
        return Ok(Limits::default());
    }
    let config = |problem: String| SecretsError::Config {
        path: path.clone(),
        problem,
    };
    let text = std::fs::read_to_string(&path)
        .map_err(|error| config(format!("cannot be read: {error}")))?;
    let parsed = Config::parse(&text).map_err(|error| config(error.message().to_owned()))?;
    Ok(parsed.limits())
}

/// Runs the scanner on the staged files and reads what it found, kept to the staged files.
fn scan(
    root: &Path,
    places: &Locations,
    staged: &[String],
    limits: Limits,
) -> Result<Vec<codebase_core::diagnostics::Diagnostic>, SecretsError> {
    let folder = ConfigurationFolder::create()?;
    let source = git_directory(root, places)?;
    let scan = Scan::new(&folder.file, &folder.ignore, &source)?;
    let command_name = format!("{} git --staged", scan.executable());
    let failure = |message: String| SecretsError::Scanner {
        provider: scan.provider().to_owned(),
        command: command_name.clone(),
        message,
    };
    let mut provider = Command::new(scan.executable());
    provider
        .args(scan.args())
        .envs(scanner_places(places, &source))
        .current_dir(root);
    let bounds = runner::Limits {
        timeout: limits.timeout(),
        output_bytes: usize::try_from(limits.output_bytes()).unwrap_or(usize::MAX),
    };
    let output = runner::run(provider, bounds).map_err(|error| match error {
        RunError::Start(source) if source.kind() == std::io::ErrorKind::NotFound => failure(format!(
            "cannot be found: install {} {} or put it on the PATH",
            scan.provider(),
            codebase_secrets::SCANNER_VERSION
        )),
        RunError::Start(source) => failure(format!("cannot be started: {source}")),
        RunError::TimedOut { .. } => failure(format!(
            "did not end within the timeout of {} s; it was stopped: raise `limits.timeout_seconds` \
             in {}",
            limits.timeout_seconds(),
            Path::new(FOLDER).join(CONFIG_FILE).display()
        )),
        RunError::OutputLimit => failure(format!(
            "printed more than the output limit of {} MiB on stdout; it was stopped: raise \
             `limits.output_mib` in {}",
            limits.output_mib(),
            Path::new(FOLDER).join(CONFIG_FILE).display()
        )),
        RunError::Io(source) => failure(format!("cannot be followed: {source}")),
    })?;
    // What the scanner said on stderr is dropped, not shown: it may hold what it read.
    let status = output.code.map_or(Status::Killed, Status::Exited);
    // A refusal of the report says where and what kind, never a byte of what was read (the
    // core's reader sees to it), and the scanner's stderr is not added.
    let findings = output::read(scan.output(), scan.provider(), status, &output.stdout)
        .map_err(|error| failure(error.to_string()))?;
    codebase_secrets::normalise(findings.diagnostics, staged)
        .map_err(|mismatch| failure(mismatch.to_string()))
}

/// The folder of one run where the configuration is written: new, private to the user, outside
/// every repository, and removed when the run ends, whatever the end.
struct ConfigurationFolder {
    folder: PathBuf,
    file: PathBuf,
    /// An empty ignore file: the scanner reads this one, not a repository's `.gitleaksignore`.
    ignore: PathBuf,
}

impl ConfigurationFolder {
    fn create() -> Result<Self, SecretsError> {
        let base = std::env::temp_dir();
        let fail = |source: std::io::Error| SecretsError::Configuration {
            folder: base.clone(),
            source,
        };
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let folder = base.join(format!("codebase-secrets-{}-{nanos}", std::process::id()));
        // Not `create_dir_all`: a folder that exists is not ours, and the run stops.
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&folder).map_err(fail)?;
        let this = Self {
            file: folder.join(CONFIGURATION_FILE),
            ignore: folder.join(IGNORE_FILE),
            folder,
        };
        let written = std::fs::File::create_new(&this.file)
            .and_then(|mut file| file.write_all(CONFIGURATION.as_bytes()))
            .and_then(|()| std::fs::File::create_new(&this.ignore).map(drop));
        // On an error `this` is dropped and the folder is removed.
        written.map_err(fail)?;
        Ok(this)
    }
}

impl Drop for ConfigurationFolder {
    fn drop(&mut self) {
        if std::fs::remove_dir_all(&self.folder).is_err() {
            // Already gone, or not ours to remove any more: nothing else can be done.
        }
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
