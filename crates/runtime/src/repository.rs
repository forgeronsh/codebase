//! Finding a repository's root and reading its `.codebase` folder.
//!
//! The root is the nearest folder, from where the command runs up, that holds the folder
//! `.codebase`. The search stops at the first folder that holds `.git`: a repository without
//! `.codebase` is refused, rather than taking the configuration of a folder that contains it.
//!
//! The repository's files are those under the root that git does not ignore, as git lists
//! them; a path that goes through a link is left out, so that nothing is read outside the
//! repository.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use codebase_core::adapter::{Adapter, AdapterError};
use codebase_core::config::{
    ADAPTER_EXTENSION, ADAPTERS_FOLDER, AssembleError, CONFIG_FILE, Codebase, Config, FOLDER,
};
use codebase_core::diagnostics::report::{Skipped, skip};
use codebase_core::ignore::{IGNORE_FILE, Ignore};
use codebase_core::project::{self, Project};

/// The variables with which git finds a repository. A git hook that runs codebase may set
/// them for another repository; git must find the root's own, as the search for `.git` did.
pub const GIT_LOCATION: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
];

/// What every git command of this module is run with so that it starts no program the repository chose, as the
/// documentation of git 2.43 lists them: the fsmonitor hook, the one program a listing starts
/// from the repository's config, and the pager, which a listing to a pipe never starts but
/// `--no-pager` rules out whatever the stream. A `-c` on the command line wins over every
/// config file and over the caller's `GIT_CONFIG_*` variables. The value is empty rather than
/// `false`: git 2.35 and before read `false` as the path of a hook, and both 2.35 and 2.43
/// read an empty value as off.
pub const GIT_NO_PROGRAM: [&str; 3] = ["--no-pager", "-c", "core.fsmonitor="];

/// A repository's configuration and adapters, read from its root.
#[derive(Debug)]
pub struct Loaded {
    /// The folder that holds `.codebase`.
    pub root: PathBuf,
    /// The configuration and the adapters it names.
    pub codebase: Codebase,
}

/// Why a repository's `.codebase` cannot be read.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// No `.codebase` folder from the start up to the repository's root.
    #[error(
        "no {FOLDER} folder in {} or above it: create {} at the root of the repository, \
         naming an adapter per intention ([intentions.lint] then adapter = \"name\"), \
         and put each adapter in {}",
        .start.display(),
        Path::new(FOLDER).join(CONFIG_FILE).display(),
        Path::new(FOLDER).join(ADAPTERS_FOLDER).join(format!("name.{ADAPTER_EXTENSION}")).display()
    )]
    NoFolder {
        /// Where the search started.
        start: PathBuf,
    },
    /// The folder exists but holds no configuration.
    #[error(
        "{} is missing: create it, naming an adapter per intention \
         ([intentions.lint] then adapter = \"name\")",
        .path.display()
    )]
    NoConfig {
        /// The configuration file expected.
        path: PathBuf,
    },
    /// A file could not be read.
    #[error("{}: cannot be read: {source}", .path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// The system's error.
        source: io::Error,
    },
    /// A file is refused, at a line when the problem has one.
    #[error("{}:{}{message}", .path.display(), .line.map_or_else(|| " ".to_owned(), |line| format!("{line}: ")))]
    Invalid {
        /// The file the problem is in.
        path: PathBuf,
        /// The line of the problem, counted from 1.
        line: Option<usize>,
        /// What is wrong, and what to do.
        message: String,
    },
    /// git could not list the repository's files.
    #[error("the files of {} cannot be listed with git: {message}", .root.display())]
    Git {
        /// The repository's root.
        root: PathBuf,
        /// git's error, or why git did not run.
        message: String,
    },
    /// The base of `--changed` is not a commit git knows.
    #[error(
        "the base `{base}` is not a commit git knows in {}: name a branch, a tag or a commit \
         that exists with `--base REF`",
        .root.display()
    )]
    UnknownBase {
        /// The repository's root.
        root: PathBuf,
        /// The base, as the caller wrote it or as the default branch was found.
        base: String,
    },
    /// `--changed` has no base: the repository has no default branch git can name.
    #[error(
        "the default branch of {} cannot be found (no `origin/HEAD`, `main` or `master`): name \
         the base to compare with `--base REF`",
        .root.display()
    )]
    NoDefaultBranch {
        /// The repository's root.
        root: PathBuf,
    },
    /// An adapter is refused.
    #[error("{}: {source}", .path.display())]
    Adapter {
        /// The adapter file.
        path: PathBuf,
        /// What is wrong.
        source: AdapterError,
    },
}

/// The nearest folder, from `start` up, that holds `.codebase`.
///
/// # Errors
///
/// [`LoadError::NoFolder`] when the search reaches a folder holding `.git`, or the top of the
/// file system, without finding `.codebase`; [`LoadError::Read`] when `start` has no absolute
/// form.
pub fn find_root(start: &Path) -> Result<PathBuf, LoadError> {
    let start = std::path::absolute(start).map_err(|source| LoadError::Read {
        path: start.to_owned(),
        source,
    })?;
    for folder in start.ancestors() {
        if folder.join(FOLDER).is_dir() {
            return Ok(folder.to_owned());
        }
        if folder.join(".git").exists() {
            break;
        }
    }
    Err(LoadError::NoFolder { start })
}

/// Finds the root from `start`, then reads the configuration and the adapters it names.
///
/// # Errors
///
/// A [`LoadError`] that names the file, and the line when there is one.
pub fn load(start: &Path) -> Result<Loaded, LoadError> {
    let root = find_root(start)?;
    let folder = root.join(FOLDER);
    let config_path = folder.join(CONFIG_FILE);
    if !config_path.is_file() {
        return Err(LoadError::NoConfig { path: config_path });
    }
    let source = read(&config_path)?;
    let config = Config::parse(&source).map_err(|error| LoadError::Invalid {
        path: config_path.clone(),
        line: error.line(),
        message: error.message().to_owned(),
    })?;
    let adapter_path = |name: &str| {
        folder
            .join(ADAPTERS_FOLDER)
            .join(format!("{name}.{ADAPTER_EXTENSION}"))
    };
    let mut adapters = BTreeMap::new();
    for name in config.adapters() {
        let path = adapter_path(name);
        // A missing file is left to the assembly, which knows the line that names it.
        if path.is_file() {
            let adapter = Adapter::parse(&read(&path)?)
                .map_err(|source| LoadError::Adapter { path, source })?;
            adapters.insert(name.to_owned(), adapter);
        }
    }
    let codebase = Codebase::assemble(config, adapters).map_err(|error| match error {
        AssembleError::Missing { adapter, line } => LoadError::Invalid {
            path: config_path.clone(),
            line: Some(line),
            message: format!(
                "the adapter `{adapter}` is not found: add {}",
                adapter_path(&adapter).display()
            ),
        },
        AssembleError::NotServed { line, source } => LoadError::Invalid {
            path: config_path.clone(),
            line: Some(line),
            message: source.to_string(),
        },
        AssembleError::NameMismatch { ref expected, .. } => LoadError::Invalid {
            path: adapter_path(expected),
            line: None,
            message: error.to_string(),
        },
    })?;
    Ok(Loaded { root, codebase })
}

/// What `.codebase/ignore.toml` leaves out of `intention`, as the paths of `files` that match
/// its patterns: nothing when the file is missing or no pattern applies.
///
/// git does the matching, with the syntax of a `.gitignore` at the root: only the patterns of
/// the file are given to it (`--exclude`, not `--exclude-standard`), so what the repository's
/// own `.gitignore` says does not enter here.
///
/// # Errors
///
/// [`LoadError::Read`] or [`LoadError::Invalid`] (with the line) for the file, and
/// [`LoadError::Git`] when git cannot be run or fails.
pub fn left_out(
    root: &Path,
    intention: &str,
    files: &[String],
) -> Result<BTreeSet<String>, LoadError> {
    let path = root.join(FOLDER).join(IGNORE_FILE);
    if !path.is_file() {
        return Ok(BTreeSet::new());
    }
    let ignore = Ignore::parse(&read(&path)?).map_err(|error| LoadError::Invalid {
        path: path.clone(),
        line: error.line(),
        message: error.message().to_owned(),
    })?;
    let patterns = ignore.patterns(intention);
    if patterns.is_empty() || files.is_empty() {
        return Ok(BTreeSet::new());
    }
    let mut args = vec![
        "ls-files".to_owned(),
        "-z".to_owned(),
        "--cached".to_owned(),
        "--others".to_owned(),
        "--ignored".to_owned(),
    ];
    args.extend(
        patterns
            .iter()
            .map(|pattern| format!("--exclude={pattern}")),
    );
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = git_success(root, &args)?;
    let matched: BTreeSet<&[u8]> = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .collect();
    Ok(files
        .iter()
        .filter(|file| matched.contains(file.as_bytes()))
        .cloned()
        .collect())
}

/// Runs git with `args` at `root`, as [`GIT_NO_PROGRAM`] and [`GIT_LOCATION`] say, and gives
/// what it printed whatever its status.
fn git_output(root: &Path, args: &[&str]) -> Result<std::process::Output, LoadError> {
    let mut git = Command::new("git");
    git.args(GIT_NO_PROGRAM).args(args).current_dir(root);
    for name in GIT_LOCATION {
        git.env_remove(name);
    }
    git.output().map_err(|error| LoadError::Git {
        root: root.to_owned(),
        message: format!("git cannot be run: {error}"),
    })
}

/// Like [`git_output`], but a status other than success is [`LoadError::Git`] with git's first
/// line of error.
fn git_success(root: &Path, args: &[&str]) -> Result<std::process::Output, LoadError> {
    let output = git_output(root, args)?;
    if output.status.success() {
        return Ok(output);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(LoadError::Git {
        root: root.to_owned(),
        message: stderr.lines().next().unwrap_or("git failed").to_owned(),
    })
}

/// What discovery found: the files it keeps, and the files it left out with the reason.
#[derive(Debug, PartialEq, Eq)]
pub struct Listing {
    /// The files, relative to the root with `/` between folders, in the order of their paths.
    pub files: Vec<String>,
    /// The files that discovery left out on purpose, by path then reason (CB-62).
    pub skipped: Vec<Skipped>,
}

/// The files under `root` that git does not ignore, tracked or not, relative to `root` with `/`
/// between folders, in the order of their paths. See [`list`] for what is left out.
///
/// # Errors
///
/// [`LoadError::Git`] when git cannot be run, or fails, for instance outside a repository.
pub fn files(root: &Path) -> Result<Vec<String>, LoadError> {
    list(root).map(|listing| listing.files)
}

/// The files under `root` that git does not ignore, and those it left out.
///
/// A file whose path goes through a link (the file itself, or one of its folders) is left out,
/// reason `link`: reading it could leave the repository. So is a path that is not UTF-8, which
/// no manifest discovery reads (`not_utf8`), and a path with a part that is more than a name on
/// some platform (`invalid_part`). Each of these is reported in [`Listing::skipped`]. A path git
/// lists that is no longer a file on disk (deleted, or a folder such as a submodule) is neither
/// kept nor reported: there is no file to account for.
///
/// # Errors
///
/// [`LoadError::Git`] when git cannot be run, or fails, for instance outside a repository.
pub fn list(root: &Path) -> Result<Listing, LoadError> {
    let output = git_success(
        root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )?;
    // A path git lists more than once (an unmerged file, one per stage) is kept once.
    let listed: BTreeSet<&[u8]> = output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .collect();
    let mut folders = BTreeMap::new();
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    for bytes in listed {
        let Ok(path) = std::str::from_utf8(bytes) else {
            skipped.push(Skipped {
                path: lossy(bytes),
                reason: skip::NOT_UTF8,
            });
            continue;
        };
        match inspect(root, path, &mut folders) {
            Verdict::Plain => files.push(path.to_owned()),
            Verdict::Skip(reason) => skipped.push(Skipped {
                path: path.to_owned(),
                reason,
            }),
            Verdict::Gone => {}
        }
    }
    skipped.sort();
    Ok(Listing { files, skipped })
}

/// A git command that runs in `root`, finds that repository whatever the caller's environment
/// says, and starts no program the repository chose (pitfall P3): every git call of the runtime
/// is made from this one, the ones that write the index and the working tree included.
pub(crate) fn git(root: &Path) -> Command {
    let mut git = Command::new("git");
    git.args(GIT_NO_PROGRAM).current_dir(root);
    for name in GIT_LOCATION {
        git.env_remove(name);
    }
    git
}

/// A git command of the staged scope: [`git`], on the index that git gave the hook this run is
/// part of. `git commit -a` and `git commit -- <path>` run the pre-commit hook with
/// `GIT_INDEX_FILE` on a temporary index that holds what the commit will contain, and that is the
/// index a staged run must read and write: the repository's own holds something else. The path
/// may be relative to the folder the hook runs in, so it is made absolute here, where that
/// folder is still the current one.
pub(crate) fn git_index(root: &Path) -> Command {
    let mut git = git(root);
    if let Some(index) = std::env::var_os("GIT_INDEX_FILE").filter(|index| !index.is_empty()) {
        let index = PathBuf::from(index);
        let index = if index.is_absolute() {
            index
        } else {
            std::env::current_dir().map_or(index.clone(), |current| current.join(&index))
        };
        git.env("GIT_INDEX_FILE", index);
    }
    git
}

/// The regular files git has in its index that differ from the last commit (added, copied,
/// modified, type changed), relative to `root` with `/` between folders; the files of the index that the
/// commit already has, and the files it would delete, are not in it. A path that is not UTF-8
/// has each invalid byte replaced, as [`list`] reports it.
///
/// # Errors
///
/// [`LoadError::Git`] when git cannot be run, or fails, for instance outside a repository.
pub fn staged(root: &Path) -> Result<BTreeSet<String>, LoadError> {
    let mut git = git_index(root);
    git.args([
        "diff",
        "--cached",
        "--raw",
        "-z",
        "--relative",
        "--no-renames",
        "--no-ext-diff",
        "--diff-filter=ACMRT",
    ]);
    let output = run(root, git)?;
    // `:<old mode> <new mode> <old id> <new id> <status>` NUL path NUL, per file. Only an entry
    // that is a regular file in the index is a staged file: a staged link or submodule has no
    // content to run on, and whatever the working tree holds at its path is not what is staged.
    let mut records = output.split(|byte| *byte == 0);
    let mut found = BTreeSet::new();
    while let (Some(header), Some(path)) = (records.next(), records.next()) {
        let regular = header
            .split(|byte| *byte == b' ')
            .nth(1)
            .is_some_and(|mode| mode == b"100644" || mode == b"100755");
        if regular {
            found.insert(lossy(path));
        }
    }
    Ok(found)
}

/// The files whose working-tree copy differs from what git has in its index, relative to `root`
/// with `/` between folders. A file that is staged and in this list has changes that are not
/// staged.
///
/// # Errors
///
/// [`LoadError::Git`] when git cannot be run, or fails, for instance outside a repository.
pub fn unstaged(root: &Path) -> Result<BTreeSet<String>, LoadError> {
    let mut git = git_index(root);
    git.args([
        "diff",
        "--name-only",
        "-z",
        "--relative",
        "--no-renames",
        "--no-ext-diff",
    ]);
    Ok(paths(&run(root, git)?))
}

/// What a git command printed on stdout.
fn run(root: &Path, mut git: Command) -> Result<Vec<u8>, LoadError> {
    let git_error = |message: String| LoadError::Git {
        root: root.to_owned(),
        message,
    };
    let output = git
        .output()
        .map_err(|error| git_error(format!("git cannot be run: {error}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(git_error(
            stderr.lines().next().unwrap_or("git failed").to_owned(),
        ));
    }
    Ok(output.stdout)
}

/// The paths of a `-z` output.
fn paths(output: &[u8]) -> BTreeSet<String> {
    output
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(lossy)
        .collect()
}

/// What [`list`] gives, narrowed to the files that are staged: the staged scope of a run. The
/// files left out are those of the staged files only.
///
/// # Errors
///
/// [`LoadError::Git`] when git cannot be run, or fails, for instance outside a repository.
pub fn list_staged(root: &Path) -> Result<Listing, LoadError> {
    let staged = staged(root)?;
    let Listing { files, skipped } = list(root)?;
    Ok(Listing {
        files: files
            .into_iter()
            .filter(|path| staged.contains(path))
            .collect(),
        skipped: skipped
            .into_iter()
            .filter(|skipped| staged.contains(&skipped.path))
            .collect(),
    })
}

/// The commit `reference` names, as its full hash, or `None` when git knows no such commit.
/// The reference is resolved with `--end-of-options`, so that a name that reads as an option is
/// a name git does not know, never an option.
fn commit_of(root: &Path, reference: &str) -> Result<Option<String>, LoadError> {
    let spec = format!("{reference}^{{commit}}");
    let output = git_output(
        root,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &spec,
        ],
    )?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(Some(
        String::from_utf8_lossy(&output.stdout).trim().to_owned(),
    ))
}

/// The default branch of the repository: the one `origin/HEAD` points at, else `main` or
/// `master`, local or on `origin`.
fn default_branch(root: &Path) -> Result<Option<String>, LoadError> {
    let pointed = git_output(
        root,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    )?;
    if pointed.status.success() {
        let name = String::from_utf8_lossy(&pointed.stdout).trim().to_owned();
        if !name.is_empty() && commit_of(root, &name)?.is_some() {
            return Ok(Some(name));
        }
    }
    for name in ["main", "master", "origin/main", "origin/master"] {
        if commit_of(root, name)?.is_some() {
            return Ok(Some(name.to_owned()));
        }
    }
    Ok(None)
}

/// The files under `root` that changed since a base, relative to `root` with `/` between
/// folders: those that differ from the merge base of `HEAD` and the base (committed, staged or
/// not), and the new files git does not ignore. A file the change deleted is named too: it is
/// for the caller to keep only those that [`list`] finds on disk.
///
/// The base is `base` when given, else the default branch (see [`default_branch`]).
///
/// # Errors
///
/// [`LoadError::UnknownBase`] when the base is not a commit git knows, [`LoadError::NoDefaultBranch`]
/// when none is given and none is found, and [`LoadError::Git`] when git fails, for instance
/// when `HEAD` has no commit yet.
pub fn changed(root: &Path, base: Option<&str>) -> Result<BTreeSet<String>, LoadError> {
    let (reference, resolved) = match base {
        Some(reference) => (reference.to_owned(), commit_of(root, reference)?),
        None => {
            let name = default_branch(root)?.ok_or_else(|| LoadError::NoDefaultBranch {
                root: root.to_owned(),
            })?;
            let resolved = commit_of(root, &name)?;
            (name, resolved)
        }
    };
    let resolved = resolved.ok_or_else(|| LoadError::UnknownBase {
        root: root.to_owned(),
        base: reference,
    })?;
    let merge_base = git_success(root, &["merge-base", "HEAD", &resolved])?;
    let merge_base = String::from_utf8_lossy(&merge_base.stdout)
        .trim()
        .to_owned();
    // `--relative` gives paths from `root` and only those under it; without renames a moved file
    // is its old path, deleted, and its new one. Nothing here starts a diff or a text program.
    let tracked = git_success(
        root,
        &[
            "diff",
            "--name-only",
            "-z",
            "--relative",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            &merge_base,
            "--",
        ],
    )?;
    let untracked = git_success(root, &["ls-files", "-z", "--others", "--exclude-standard"])?;
    Ok(tracked
        .stdout
        .split(|byte| *byte == 0)
        .chain(untracked.stdout.split(|byte| *byte == 0))
        .filter(|path| !path.is_empty())
        .filter_map(|path| std::str::from_utf8(path).ok())
        .map(str::to_owned)
        .collect())
}

/// `bytes` as text, each invalid byte replaced by U+FFFD (`String::from_utf8_lossy` replaces a
/// whole invalid sequence by one, so a reader could not tell how many bytes were wrong).
fn lossy(bytes: &[u8]) -> String {
    let mut text = String::new();
    let mut rest = bytes;
    while let Err(error) = std::str::from_utf8(rest) {
        let (valid, after) = rest.split_at(error.valid_up_to());
        text.push_str(&String::from_utf8_lossy(valid));
        let bad = error.error_len().unwrap_or(after.len());
        text.extend(std::iter::repeat_n('\u{FFFD}', bad));
        rest = after.get(bad..).unwrap_or_default();
    }
    text.push_str(&String::from_utf8_lossy(rest));
    text
}

/// What discovery decides about one listed path.
#[derive(Clone, Copy)]
enum Verdict {
    /// A regular file reached through no link.
    Plain,
    /// Left out, and reported with this reason.
    Skip(&'static str),
    /// Not a file on disk: nothing to keep and nothing to report.
    Gone,
}

/// Whether `path` is a regular file reached from `root` through no link. `folders` remembers
/// the answer for each folder already looked at.
fn inspect(root: &Path, path: &str, folders: &mut BTreeMap<String, Verdict>) -> Verdict {
    let mut parts = path.split('/').peekable();
    let mut relative = String::new();
    let mut on_disk = root.to_owned();
    while let Some(part) = parts.next() {
        // git lists no `..` nor `.`; anything that could climb is refused all the same, and so
        // is a name that is more than a name on some platform: on Windows `\` separates and
        // `C:` or a stream name leaves the folder, so `push` could climb out of the root.
        if !is_plain_name(part) {
            return Verdict::Skip(skip::INVALID_PART);
        }
        if !relative.is_empty() {
            relative.push('/');
        }
        relative.push_str(part);
        on_disk.push(part);
        let last = parts.peek().is_none();
        if last {
            return match std::fs::symlink_metadata(&on_disk) {
                Ok(meta) if meta.is_file() => Verdict::Plain,
                Ok(meta) if meta.is_symlink() => Verdict::Skip(skip::LINK),
                Ok(_) | Err(_) => Verdict::Gone,
            };
        }
        let verdict = *folders.entry(relative.clone()).or_insert_with(|| {
            match std::fs::symlink_metadata(&on_disk) {
                Ok(meta) if meta.is_dir() => Verdict::Plain,
                Ok(meta) if meta.is_symlink() => Verdict::Skip(skip::LINK),
                Ok(_) | Err(_) => Verdict::Gone,
            }
        });
        if !matches!(verdict, Verdict::Plain) {
            return verdict;
        }
    }
    Verdict::Gone
}

/// Whether a part of a listed path is a plain name, the same on every platform: not empty, not
/// `.` or `..`, and holding no `\`, `:` or NUL.
fn is_plain_name(part: &str) -> bool {
    !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', ':', '\0'])
}

/// The projects of the repository at `root`, from its `files` as [`files`] lists them.
///
/// # Errors
///
/// [`LoadError::Read`] when a manifest cannot be read, and [`LoadError::Invalid`] naming the
/// manifest that is not one.
pub fn projects(root: &Path, files: &[String]) -> Result<Vec<Project>, LoadError> {
    let on_disk = |path: &str| {
        path.split('/')
            .fold(root.to_owned(), |all, part| all.join(part))
    };
    let mut manifests = BTreeMap::new();
    for path in files.iter().filter(|path| project::is_manifest(path)) {
        manifests.insert(path.clone(), read(&on_disk(path))?);
    }
    project::discover(files, &manifests).map_err(|error| LoadError::Invalid {
        path: on_disk(error.path()),
        line: error.line(),
        message: error.message().to_owned(),
    })
}

/// The most a manifest may hold: a real one is a few kilobytes, and a repository is not trusted
/// to keep a huge or endless file out of a path discovery reads.
const MAX_MANIFEST_BYTES: u64 = 1 << 20;

/// A manifest's text, refused when it is larger than [`MAX_MANIFEST_BYTES`].
fn read(path: &Path) -> Result<String, LoadError> {
    let failed = |source| LoadError::Read {
        path: path.to_owned(),
        source,
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_MANIFEST_BYTES + 1).read_to_end(&mut bytes))
        .map_err(failed)?;
    if u64::try_from(bytes.len()).is_ok_and(|length| length > MAX_MANIFEST_BYTES) {
        return Err(LoadError::Invalid {
            path: path.to_owned(),
            line: None,
            message: format!("is larger than {MAX_MANIFEST_BYTES} bytes: it is not a manifest"),
        });
    }
    String::from_utf8(bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        .map_err(failed)
}

#[cfg(test)]
mod tests;
