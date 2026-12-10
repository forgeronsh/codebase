//! The projects of a repository and their facets, found from its manifests.
//!
//! A project is a folder that holds at least one recognised manifest; each manifest gives it a
//! facet: a language, the manifest, and the name the manifest declares. One folder can carry
//! several languages: in a napi-rs layout, a crate and its Node binding share a folder.
//!
//! Discovery reads nothing itself: it gets the repository's file paths, relative to its root
//! with `/` between folders, and the texts of the manifests among them.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

/// The manifest of a Rust crate.
pub const CARGO_MANIFEST: &str = "Cargo.toml";
/// The manifest of a Node package.
pub const NODE_MANIFEST: &str = "package.json";
/// The file whose presence beside a `package.json` makes the package TypeScript.
pub const TYPESCRIPT_CONFIG: &str = "tsconfig.json";

/// The folder of a project at the root of the repository.
pub const ROOT_FOLDER: &str = ".";

/// The language a facet is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Language {
    /// A crate: a `Cargo.toml` with a `[package]`.
    Rust,
    /// A `package.json` with a `tsconfig.json` beside it.
    TypeScript,
    /// A `package.json` without a `tsconfig.json` beside it.
    JavaScript,
}

impl Language {
    /// The language as configurations and outputs write it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::TypeScript => "typescript",
            Self::JavaScript => "javascript",
        }
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One language of a project, given by one manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facet {
    language: Language,
    manifest: String,
    name: Option<String>,
}

impl Facet {
    /// The language of the facet.
    #[must_use]
    pub const fn language(&self) -> Language {
        self.language
    }

    /// The manifest's path, relative to the repository's root.
    #[must_use]
    pub fn manifest(&self) -> &str {
        &self.manifest
    }

    /// The name the manifest declares, when it declares one.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

/// A folder of the repository with its facets, one per recognised manifest, in the order of
/// their languages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    folder: String,
    facets: Vec<Facet>,
}

impl Project {
    /// The folder, relative to the repository's root; [`ROOT_FOLDER`] for the root itself.
    #[must_use]
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// The facets, never empty.
    #[must_use]
    pub fn facets(&self) -> &[Facet] {
        &self.facets
    }
}

/// A manifest that cannot be read as one.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{path}:{}{message}", .line.map_or_else(|| " ".to_owned(), |line| format!("{line}: ")))]
pub struct ManifestError {
    path: String,
    line: Option<usize>,
    message: String,
}

impl ManifestError {
    /// The manifest's path, relative to the repository's root.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The line of the problem, counted from 1, when it has one.
    #[must_use]
    pub const fn line(&self) -> Option<usize> {
        self.line
    }

    /// What is wrong, without the path.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Whether discovery reads the file at `path`: its name is exactly that of a manifest.
#[must_use]
pub fn is_manifest(path: &str) -> bool {
    matches!(split(path).1, CARGO_MANIFEST | NODE_MANIFEST)
}

/// The projects of a repository, in the order of their folders.
///
/// `files` are the repository's file paths; `manifests` the texts of the manifests among
/// them, by path. A path of `manifests` that is not a manifest is left out.
///
/// # Errors
///
/// A [`ManifestError`] naming the first manifest, in the order of paths, that is not TOML or
/// JSON, or whose `package`, or `name`, is not of the type its format requires.
pub fn discover(
    files: &[String],
    manifests: &BTreeMap<String, String>,
) -> Result<Vec<Project>, ManifestError> {
    let mut projects: BTreeMap<&str, Vec<Facet>> = BTreeMap::new();
    for (path, text) in manifests {
        let (folder, file) = split(path);
        let facet = match file {
            CARGO_MANIFEST => cargo_facet(path, text)?,
            NODE_MANIFEST => Some(node_facet(path, text, has_typescript(files, folder))?),
            _ => None,
        };
        if let Some(facet) = facet {
            projects.entry(folder).or_default().push(facet);
        }
    }
    Ok(projects
        .into_iter()
        .map(|(folder, mut facets)| {
            facets.sort_by_key(Facet::language);
            Project {
                folder: if folder.is_empty() {
                    ROOT_FOLDER.to_owned()
                } else {
                    folder.to_owned()
                },
                facets,
            }
        })
        .collect())
}

/// The folder of a path, empty at the root, and its file name.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn has_typescript(files: &[String], folder: &str) -> bool {
    files
        .iter()
        .any(|file| split(file) == (folder, TYPESCRIPT_CONFIG))
}

/// A `rust` facet for a crate; none for a workspace that is not also a package.
fn cargo_facet(path: &str, text: &str) -> Result<Option<Facet>, ManifestError> {
    let table: toml::Table = toml::from_str(text).map_err(|error| ManifestError {
        path: path.to_owned(),
        line: error.span().map(|span| line_of(text, &span)),
        message: error.message().trim_end().to_owned(),
    })?;
    let Some(package) = table.get("package") else {
        return Ok(None);
    };
    let wrong = |message: &str| ManifestError {
        path: path.to_owned(),
        line: None,
        message: message.to_owned(),
    };
    let package = package
        .as_table()
        .ok_or_else(|| wrong("`package` must be a table: write it as [package]"))?;
    let name = match package.get("name") {
        None => None,
        Some(name) => Some(
            name.as_str()
                .ok_or_else(|| wrong("`package.name` must be a string"))?
                .to_owned(),
        ),
    };
    Ok(Some(Facet {
        language: Language::Rust,
        manifest: path.to_owned(),
        name,
    }))
}

fn node_facet(path: &str, text: &str, typescript: bool) -> Result<Facet, ManifestError> {
    let wrong = |line: Option<usize>, message: String| ManifestError {
        path: path.to_owned(),
        line,
        message,
    };
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| {
        // serde_json writes " at line L column C" after its message; the line is ours to place.
        let message = error.to_string();
        let message = message
            .rsplit_once(" at line ")
            .map_or(message.as_str(), |(before, _)| before)
            .to_owned();
        wrong(Some(error.line()).filter(|line| *line > 0), message)
    })?;
    let object = value
        .as_object()
        .ok_or_else(|| wrong(None, "a package.json must hold a JSON object".to_owned()))?;
    let name = match object.get("name") {
        None => None,
        Some(name) => Some(
            name.as_str()
                .ok_or_else(|| wrong(None, "`name` must be a string".to_owned()))?
                .to_owned(),
        ),
    };
    Ok(Facet {
        language: if typescript {
            Language::TypeScript
        } else {
            Language::JavaScript
        },
        manifest: path.to_owned(),
        name,
    })
}

/// The line, counted from 1, where a byte offset of the text falls.
fn line_of(text: &str, span: &Range<usize>) -> usize {
    text.get(..span.start)
        .map_or(0, |before| before.matches('\n').count())
        + 1
}

#[cfg(test)]
mod tests;
