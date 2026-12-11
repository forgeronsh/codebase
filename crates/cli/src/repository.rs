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
use codebase_core::project::{self, Project};

/// The variables with which git finds a repository. A git hook that runs codebase may set
/// them for another repository; git must find the root's own, as the search for `.git` did.
const GIT_LOCATION: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
];

/// What `git ls-files` is run with so that it starts no program the repository chose, as the
/// documentation of git 2.43 lists them: the fsmonitor hook, the one program a listing starts
/// from the repository's config, and the pager, which a listing to a pipe never starts but
/// `--no-pager` rules out whatever the stream. A `-c` on the command line wins over every
/// config file and over the caller's `GIT_CONFIG_*` variables. The value is empty rather than
/// `false`: git 2.35 and before read `false` as the path of a hook, and both 2.35 and 2.43
/// read an empty value as off.
const GIT_NO_PROGRAM: [&str; 3] = ["--no-pager", "-c", "core.fsmonitor="];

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

/// The files under `root` that git does not ignore, tracked or not, relative to `root` with `/`
/// between folders, in the order of their paths.
///
/// A file whose path goes through a link (the file itself, or one of its folders) is left out:
/// reading it could leave the repository. So is a path that is not UTF-8, which no manifest
/// discovery reads, and a path git lists that is no longer a file on disk.
///
/// # Errors
///
/// [`LoadError::Git`] when git cannot be run, or fails, for instance outside a repository.
pub fn files(root: &Path) -> Result<Vec<String>, LoadError> {
    let git_error = |message: String| LoadError::Git {
        root: root.to_owned(),
        message,
    };
    let mut git = Command::new("git");
    git.args(GIT_NO_PROGRAM)
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(root);
    for name in GIT_LOCATION {
        git.env_remove(name);
    }
    let output = git
        .output()
        .map_err(|error| git_error(format!("git cannot be run: {error}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(git_error(
            stderr.lines().next().unwrap_or("git failed").to_owned(),
        ));
    }
    // A path git lists more than once (an unmerged file, one per stage) is kept once.
    let listed: BTreeSet<&str> = output
        .stdout
        .split(|byte| *byte == 0)
        .filter_map(|path| std::str::from_utf8(path).ok())
        .filter(|path| !path.is_empty())
        .collect();
    let mut links = BTreeMap::new();
    Ok(listed
        .into_iter()
        .filter(|path| is_plain_file(root, path, &mut links))
        .map(str::to_owned)
        .collect())
}

/// Whether `path` is a regular file reached from `root` through no link. `folders` remembers
/// the answer for each folder already looked at.
fn is_plain_file(root: &Path, path: &str, folders: &mut BTreeMap<String, bool>) -> bool {
    let mut parts = path.split('/').peekable();
    let mut relative = String::new();
    let mut on_disk = root.to_owned();
    while let Some(part) = parts.next() {
        // git lists no `..` nor `.`; anything that could climb is refused all the same, and so
        // is a name that is more than a name on some platform: on Windows `\` separates and
        // `C:` or a stream name leaves the folder, so `push` could climb out of the root.
        if !is_plain_name(part) {
            return false;
        }
        if !relative.is_empty() {
            relative.push('/');
        }
        relative.push_str(part);
        on_disk.push(part);
        let last = parts.peek().is_none();
        if last {
            return std::fs::symlink_metadata(&on_disk).is_ok_and(|meta| meta.is_file());
        }
        let plain = *folders
            .entry(relative.clone())
            .or_insert_with(|| std::fs::symlink_metadata(&on_disk).is_ok_and(|meta| meta.is_dir()));
        if !plain {
            return false;
        }
    }
    false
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
