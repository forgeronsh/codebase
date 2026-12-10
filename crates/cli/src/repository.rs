//! Finding a repository's root and reading its `.codebase` folder.
//!
//! The root is the nearest folder, from where the command runs up, that holds the folder
//! `.codebase`. The search stops at the first folder that holds `.git`: a repository without
//! `.codebase` is refused, rather than taking the configuration of a folder that contains it.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use codebase_core::adapter::{Adapter, AdapterError};
use codebase_core::config::{
    ADAPTER_EXTENSION, ADAPTERS_FOLDER, AssembleError, CONFIG_FILE, Codebase, Config, FOLDER,
};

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

fn read(path: &Path) -> Result<String, LoadError> {
    std::fs::read_to_string(path).map_err(|source| LoadError::Read {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests;
