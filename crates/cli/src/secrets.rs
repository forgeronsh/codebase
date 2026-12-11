//! `codebase secrets`: runs a secret scanner on one scope and shows each finding by rule, file and
//! line. The scopes are `--staged`, the content of the index and not the working tree;
//! `--range <base>..<head>`, the commits that `head` has and `base` has not; and `--history`, every
//! commit. A finding of a range or of the history also names its commit.
//!
//! The scanner and what it is told live in `codebase-secrets`; this module is the wiring: it
//! lists the staged files, or resolves and lists the commits, with git, writes the configuration
//! Codebase gives the scanner in a folder of its own that no repository chose, runs the scanner
//! through the runner with the limits of a provider, reads its report with the core, and prints
//! a result.
//!
//! No output of this command holds a secret's value or a hash of it, whatever the scanner prints:
//! the core's reader of the report never reads the fields that hold it, a finding says a rule,
//! a file, a line and for a commit its id in a sentence of Codebase's own, the source of a
//! finding is never shown, and what the scanner printed on stderr is never repeated, since a
//! scanner that fails may print what it was reading.
//!
//! Exit codes: 0 when nothing was found, 1 when a secret was found, 2 when Codebase could not
//! give the result: a usage error, a folder that is not a git repository, a scanner that cannot
//! be found or started, does not end with 0 or 1, passes a limit or prints a report that cannot
//! be read in full or names a file that is not staged, or a commit that is not in the scope; a
//! revision that is not a commit; the history of a shallow clone, which is not the history. With
//! no result, stdout is empty and the error is on stderr, even with `--json`.
//!
//! The index is the one git gives the process: inside a git hook, the environment names the
//! index the commit will take, which is the one to scan. Git gives it as a path relative to the
//! work tree at a plain `git commit` (`GIT_INDEX_FILE=.git/index`), and the scanner runs git in
//! the git directory, where that path leads nowhere: the index would be read as empty and the
//! scan would end with "no findings". So the variables that locate the repository are made
//! absolute, from the folder the command started in, before any program is run with them.

use std::collections::HashSet;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use codebase_core::config::{CONFIG_FILE, Config, FOLDER, Limits};
use codebase_core::diagnostics::Diagnostic;
use codebase_core::diagnostics::json::to_json;
use codebase_core::diagnostics::report::Report;
use codebase_core::diagnostics::terminal::{self, ColorChoice, ColorEnv, Mode, Style};
use codebase_core::output::{self, Status};
use codebase_secrets::{CONFIGURATION, CONFIGURATION_FILE, CommitId, IGNORE_FILE, Scan, Scope};

use crate::repository::GIT_LOCATION;
use crate::runner::{self, RunError};

/// The exit code when Codebase could not give a result.
const NO_RESULT: u8 = 2;

/// What git is run with so that it starts no program the repository chose (see
/// `repository.rs`): no pager, no fsmonitor hook.
const GIT_NO_PROGRAM: [&str; 3] = ["--no-pager", "-c", "core.fsmonitor="];

/// What is added to the name of a revision that is not a commit, in a shallow clone.
const SHALLOW_HINT: &str = "; this clone is shallow, so the commit may only be missing from it: \
                            fetch more history (`git fetch --unshallow`)";

/// What a run is asked to scan: the scope as a person gave it, before its revisions are resolved.
enum Request {
    Staged,
    Range { base: String, head: String },
    History,
}

/// Why `codebase secrets` gives no result.
#[derive(Debug, thiserror::Error)]
enum SecretsError {
    #[error(
        "{}: run `codebase secrets --staged` for the files staged for the next commit, \
         `codebase secrets --range <base>..<head>` for the commits of a range, or \
         `codebase secrets --history` for every commit, and add `--json` for an agent",
        .0
    )]
    Usage(String),
    #[error("`{revision}` is not a commit of this repository{}", if *.shallow { SHALLOW_HINT } else { "" })]
    NotACommit { revision: String, shallow: bool },
    #[error(
        "the history of this clone is not complete (it is shallow), so a scan of it would miss \
         secrets: fetch the rest with `git fetch --unshallow`"
    )]
    Shallow,
    #[error(
        "the range reaches the edge of this shallow clone: a commit of it has parents that are \
         not here, so a scan would miss commits of the range: fetch the rest with \
         `git fetch --unshallow`, or deeper (`git fetch --deepen=<n>`)"
    )]
    ShallowRange,
    #[error(
        "the scope holds a merge commit and this git cannot show what a merge changed \
         (`--remerge-diff`, git 2.36 or later), so a secret that only the merge brings would be \
         missed: use a newer git"
    )]
    NoRemergeDiff,
    #[error(
        "the scope holds the octopus merge `{0}` (three parents or more): git does not show what \
         such a merge changed (`--remerge-diff` skips it), so a secret that only the merge brings \
         would be missed: scan a range that leaves it out, and check that merge by hand"
    )]
    Octopus(String),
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
    let (request, json) = parse(args)?;
    let started = Instant::now();
    let start = std::env::current_dir().map_err(SecretsError::CurrentDir)?;
    let places = locations(&start);
    let root = toplevel(&start, &places)?;
    let limits = limits(&root)?;
    let mut files_checked = None;
    let diagnostics = match request {
        Request::Staged => {
            let staged = staged_files(&root, &places)?;
            files_checked = Some(u32::try_from(staged.len()).unwrap_or(u32::MAX));
            if staged.is_empty() {
                // Nothing to look at: the scanner is not run.
                Vec::new()
            } else {
                let found = run_scanner(&root, &places, &Scope::Staged, false, limits)?;
                codebase_secrets::normalise(found, &staged)
                    .map_err(|mismatch| scanner_failure(&Scope::Staged, mismatch.to_string()))?
            }
        }
        Request::Range { base, head } => {
            let base = resolve(&root, &places, &base)?;
            let head = resolve(&root, &places, &head)?;
            let range = format!("{}..{}", base.as_str(), head.as_str());
            commits_scan(&root, &places, Scope::Range { base, head }, &range, limits)?
        }
        Request::History => {
            if is_shallow(&root, &places) {
                return Err(SecretsError::Shallow);
            }
            commits_scan(&root, &places, Scope::History, "--all", limits)?
        }
    };
    let mut report = Report::new(env!("CARGO_PKG_VERSION"), diagnostics)
        .duration_ms(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
    if let Some(files) = files_checked {
        report = report.files_checked(files);
    }
    let code = report.exit_code();
    if json {
        let document = to_json(&report).map_err(|error| SecretsError::Json(error.to_string()))?;
        println!("{document}");
    } else {
        // No source is given to the result: the text of a file may hold the secret, and an
        // excerpt would show it.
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

/// The options: one scope, `--staged`, `--range <base>..<head>` (or `--range=<base>..<head>`) or
/// `--history`, and `--json`.
fn parse(args: &[String]) -> Result<(Request, bool), SecretsError> {
    let mut json = false;
    let mut request: Option<Request> = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let scope = match arg.as_str() {
            "--json" => {
                json = true;
                continue;
            }
            "--staged" => Request::Staged,
            "--history" => Request::History,
            "--range" => {
                let value = args.next().ok_or_else(|| {
                    SecretsError::Usage("`--range` needs `<base>..<head>`".to_owned())
                })?;
                range(value)?
            }
            other => match other.strip_prefix("--range=") {
                Some(value) => range(value)?,
                None => {
                    return Err(SecretsError::Usage(format!("unknown option `{other}`")));
                }
            },
        };
        if request.replace(scope).is_some() {
            return Err(SecretsError::Usage(
                "one scope only: `--staged`, `--range` or `--history`".to_owned(),
            ));
        }
    }
    let request = request.ok_or_else(|| {
        SecretsError::Usage(
            "no scope given: choose `--staged`, `--range <base>..<head>` or `--history`".to_owned(),
        )
    })?;
    Ok((request, json))
}

/// The two revisions of `<base>..<head>`, as typed: neither is empty, and there are exactly two.
fn range(text: &str) -> Result<Request, SecretsError> {
    let invalid = || {
        SecretsError::Usage(
            "a range is `<base>..<head>`, two revisions with two dots between them".to_owned(),
        )
    };
    let (base, head) = text.split_once("..").ok_or_else(invalid)?;
    if base.is_empty() || head.is_empty() || head.starts_with('.') || head.contains("..") {
        return Err(invalid());
    }
    Ok(Request::Range {
        base: base.to_owned(),
        head: head.to_owned(),
    })
}

fn git_output(
    root: &Path,
    places: &Locations,
    args: &[&str],
) -> Result<std::process::Output, SecretsError> {
    Command::new("git")
        .args(GIT_NO_PROGRAM)
        .args(args)
        .envs(places.iter().map(|(name, path)| (name, path)))
        .current_dir(root)
        .output()
        .map_err(|error| SecretsError::Git(format!("git cannot be run: {error}")))
}

fn git(root: &Path, places: &Locations, args: &[&str]) -> Result<Vec<u8>, SecretsError> {
    let output = git_output(root, places, args)?;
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

/// Whether the repository is a shallow clone, which holds only part of its history.
fn is_shallow(root: &Path, places: &Locations) -> bool {
    git(root, places, &["rev-parse", "--is-shallow-repository"])
        .is_ok_and(|printed| printed.trim_ascii() == b"true")
}

/// The commit a revision names, by its full id. A revision that starts with `-` is an option to
/// git, never a revision (no reference can start with one), so git is not asked.
fn resolve(root: &Path, places: &Locations, revision: &str) -> Result<CommitId, SecretsError> {
    let not_a_commit = || SecretsError::NotACommit {
        revision: revision.to_owned(),
        shallow: is_shallow(root, places),
    };
    if revision.starts_with('-') {
        return Err(not_a_commit());
    }
    let output = git_output(
        root,
        places,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{revision}^{{commit}}"),
        ],
    )?;
    if !output.status.success() {
        return Err(not_a_commit());
    }
    let printed = String::from_utf8_lossy(&output.stdout);
    CommitId::parse(printed.trim()).map_err(|_| not_a_commit())
}

/// Runs the scanner on a scope of commits, named for git by `revisions` (`<base>..<head>` or
/// `--all`), and keeps what it found to the commits git lists for that scope.
///
/// Two things git knows and the scanner does not are settled here. A shallow clone's edge is a
/// commit whose parents are missing: a range that holds one is refused, for the commits between
/// are not here to be read. A merge commit is shown by `git log -p` with no diff, so a scope that
/// holds one is read with what each merge changed against git's own automatic merge.
fn commits_scan(
    root: &Path,
    places: &Locations,
    scope: Scope,
    revisions: &str,
    limits: Limits,
) -> Result<Vec<Diagnostic>, SecretsError> {
    let printed = git(root, places, &["rev-list", revisions])?;
    let commits: HashSet<String> = String::from_utf8_lossy(&printed)
        .lines()
        .map(str::to_owned)
        .collect();
    if commits.is_empty() {
        // Nothing to look at: the scanner is not run.
        return Ok(Vec::new());
    }
    if is_shallow(root, places) && holds_shallow_edge(root, places, &commits)? {
        return Err(SecretsError::ShallowRange);
    }
    let merges: HashSet<String> = String::from_utf8_lossy(&git(
        root,
        places,
        &["rev-list", "--min-parents=2", revisions],
    )?)
    .lines()
    .map(str::to_owned)
    .collect();
    if !merges.is_empty() {
        let printed = git(root, places, &["rev-list", "--min-parents=3", revisions])?;
        if let Some(octopus) = String::from_utf8_lossy(&printed).lines().next() {
            return Err(SecretsError::Octopus(octopus.to_owned()));
        }
    }
    if !merges.is_empty()
        && git(root, places, &["log", "--remerge-diff", "-n", "0", "--all"]).is_err()
    {
        return Err(SecretsError::NoRemergeDiff);
    }
    let found = run_scanner(root, places, &scope, !merges.is_empty(), limits)?;
    let mut kept = codebase_secrets::normalise_commits(found, &commits)
        .map_err(|outside| scanner_failure(&scope, outside.to_string()))?;
    for finding in &mut kept {
        name_the_file_of_a_merge(root, places, finding, &merges);
    }
    Ok(kept)
}

/// Whether one of `commits` is on the edge of a shallow clone: git's `shallow` file lists the
/// commits whose parents were cut off.
fn holds_shallow_edge(
    root: &Path,
    places: &Locations,
    commits: &HashSet<String>,
) -> Result<bool, SecretsError> {
    let printed = git(root, places, &["rev-parse", "--git-path", "shallow"])?;
    let text = String::from_utf8_lossy(&printed);
    let path = root.join(text.trim_end_matches(['\n', '\r']));
    let edge = std::fs::read_to_string(&path).map_err(|error| {
        SecretsError::Git(format!(
            "the shallow file of the clone cannot be read: {error}"
        ))
    })?;
    Ok(edge.lines().any(|line| commits.contains(line.trim())))
}

/// gitleaks names the file of a conflict a merge resolved `b/<path>`, as git's header of such a
/// file confuses its reader. For a finding of a merge named `b/<path>`, the file is `<path>` when
/// the merge resolved a conflict in `<path>` and did not change a file named `b/<path>` itself. A
/// merge that does both keeps the name gitleaks gave: the finding is still reported, with its
/// commit.
fn name_the_file_of_a_merge(
    root: &Path,
    places: &Locations,
    finding: &mut Diagnostic,
    merges: &HashSet<String>,
) {
    let Some(commit) = codebase_secrets::commit_of(finding) else {
        return;
    };
    if !merges.contains(commit) {
        return;
    }
    let commit = commit.to_owned();
    let Some(location) = finding.location.as_mut() else {
        return;
    };
    let Some(stripped) = location.path.strip_prefix("b/").map(str::to_owned) else {
        return;
    };
    let Some(sections) = merge_sections(root, places, &commit) else {
        return;
    };
    if sections.conflicted.contains(&stripped) && !sections.changed.contains(&location.path) {
        location.path = stripped;
    }
}

/// The files a merge changed against git's own automatic merge of its parents, and those of them
/// where that automatic merge had a conflict, as `git show --remerge-diff` prints them.
struct MergeSections {
    changed: HashSet<String>,
    conflicted: HashSet<String>,
}

fn merge_sections(root: &Path, places: &Locations, commit: &str) -> Option<MergeSections> {
    let printed = git(
        root,
        places,
        &[
            "-c",
            "core.quotepath=off",
            "show",
            "--remerge-diff",
            "--format=",
            "-U0",
            "--no-color",
            "--no-ext-diff",
            commit,
        ],
    )
    .ok()?;
    let text = String::from_utf8_lossy(&printed);
    let mut sections = MergeSections {
        changed: HashSet::new(),
        conflicted: HashSet::new(),
    };
    let mut in_hunk = false;
    let mut conflict = false;
    for line in text.lines() {
        if line.starts_with("diff --git ") {
            in_hunk = false;
            conflict = false;
        } else if in_hunk {
            continue;
        } else if line.starts_with("remerge CONFLICT") {
            conflict = true;
        } else if let Some(path) = line.strip_prefix("+++ b/") {
            sections.changed.insert(path.to_owned());
            if conflict {
                sections.conflicted.insert(path.to_owned());
            }
        } else if line.starts_with("@@") {
            in_hunk = true;
        }
    }
    Some(sections)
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

/// What the scanner is called in a message about a run of it, without the files it is given.
fn command_name(scope: &Scope) -> String {
    let scope = match scope {
        Scope::Staged => "--staged",
        Scope::Range { .. } => "--log-opts=<range>",
        Scope::History => "--log-opts=--all",
    };
    format!("{} git {scope}", codebase_secrets::PROVIDER)
}

/// A scanner that gave no result for `scope`, with the reason.
fn scanner_failure(scope: &Scope, message: String) -> SecretsError {
    SecretsError::Scanner {
        provider: codebase_secrets::PROVIDER.to_owned(),
        command: command_name(scope),
        message,
    }
}

/// Runs the scanner on `scope` and reads what it found, as the core reads it. What it found is
/// not yet checked against the scope.
fn run_scanner(
    root: &Path,
    places: &Locations,
    scope: &Scope,
    merges: bool,
    limits: Limits,
) -> Result<Vec<Diagnostic>, SecretsError> {
    let folder = ConfigurationFolder::create()?;
    let source = git_directory(root, places)?;
    let scan = Scan::new(scope, &folder.file, &folder.ignore, &source)?;
    let scan = if merges { scan.reading_merges() } else { scan };
    let failure = |message: String| scanner_failure(scope, message);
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
    Ok(findings.diagnostics)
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
