//! Routing: which adapter covers which files, for an intention.
//!
//! The provider of a file is chosen by the file's type ([`FileType`]), not by the language of
//! its project: one folder can hold several languages, and a provider can serve several types.
//! For an intention, a file's adapter is, in order:
//!
//! 1. the exception of the nearest folder, the file's own folder first and then each folder
//!    above it, that names the file's language;
//! 2. the intention's default for that language;
//! 3. the adapter the intention names alone, when it declares that language.
//!
//! A file with no known type, or no adapter at any step, is not covered. Each file is routed to
//! at most one adapter, and that adapter declares the file's language: [`Codebase::assemble`]
//! refuses a configuration that gives a language to an adapter that does not declare it, and
//! the third step checks it here.
//!
//! The function reads nothing and runs nothing: it gets paths, relative to the repository's root
//! with `/` between folders, as git lists them. It does not normalise them: a path that is not
//! clean (`./a.ts`, `a/../b.ts`, an absolute or empty one, a `\`) is refused with the same check
//! as a provider's, since it would otherwise fall to the wrong adapter.
//!
//! ```
//! use std::collections::BTreeMap;
//!
//! use codebase_core::adapter::Adapter;
//! use codebase_core::config::{Codebase, Config};
//! use codebase_core::routing::route;
//!
//! let adapter = |name: &str, language: &str| {
//!     Adapter::parse(&format!(
//!         "name = \"{name}\"\nprovider = \"{name}\"\nexecutable = \"{name}\"\n\n\
//!          [intentions.lint]\noutput = \"codebase-json\"\ncapabilities = [\"check\"]\n\
//!          check = [\"--check\"]\nlanguages = [\"{language}\"]\n"
//!     ))
//! };
//! let config = Config::parse("[intentions.lint.default]\nrust = \"clippy\"\n")?;
//! let codebase = Codebase::assemble(
//!     config,
//!     BTreeMap::from([("clippy".to_owned(), adapter("clippy", "rust")?)]),
//! )?;
//! let routing = route(&codebase, "lint", ["src/lib.rs", "README.md"])?;
//! assert_eq!(routing.routes()[0].adapter(), "clippy");
//! assert_eq!(routing.routes()[0].files(), ["src/lib.rs"]);
//! assert_eq!(routing.uncovered(), ["README.md"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, BTreeSet};

use crate::config::Codebase;
use crate::filetype::FileType;
use crate::output::check_path;

/// A path given to [`route`] that is not a clean path relative to the root.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{reason}")]
pub struct RouteError {
    reason: String,
}

/// The files one adapter covers for an intention.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    adapter: String,
    files: Vec<String>,
}

impl Route {
    /// The adapter's name.
    #[must_use]
    pub fn adapter(&self) -> &str {
        &self.adapter
    }

    /// The files it covers, never empty, in the order they were given.
    #[must_use]
    pub fn files(&self) -> &[String] {
        &self.files
    }
}

/// Which adapter covers which files, and the files no adapter covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routing {
    routes: Vec<Route>,
    uncovered: Vec<String>,
}

impl Routing {
    /// The adapters that cover at least one file, in name order.
    #[must_use]
    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    /// The files no adapter covers, in the order they were given.
    #[must_use]
    pub fn uncovered(&self) -> &[String] {
        &self.uncovered
    }
}

/// Routes the `files` to the adapters that cover them for `intention`. A file given twice is
/// routed once. An intention the configuration does not name covers nothing.
///
/// # Errors
///
/// A [`RouteError`] for the first path that is not relative to the root with `/` between clean
/// names: empty, absolute, with a `\`, a NUL, or an empty, `.` or `..` name.
pub fn route<I, S>(codebase: &Codebase, intention: &str, files: I) -> Result<Routing, RouteError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut seen = BTreeSet::new();
    let mut routed: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut uncovered = Vec::new();
    for file in files {
        let file = file.as_ref();
        check_path(file).map_err(|reason| RouteError { reason })?;
        if !seen.insert(file.to_owned()) {
            continue;
        }
        match adapter_of(codebase, intention, file) {
            Some(adapter) => routed.entry(adapter).or_default().push(file.to_owned()),
            None => uncovered.push(file.to_owned()),
        }
    }
    Ok(Routing {
        routes: routed
            .into_iter()
            .map(|(adapter, files)| Route {
                adapter: adapter.to_owned(),
                files,
            })
            .collect(),
        uncovered,
    })
}

/// The adapter that covers the file for the intention.
fn adapter_of<'a>(codebase: &'a Codebase, intention: &str, file: &str) -> Option<&'a str> {
    let config = codebase.config();
    let language = FileType::of_path(file)?;
    let named = nearest_exception(config.exceptions(intention), file, language)
        .or_else(|| {
            config
                .defaults(intention)
                .find_map(|(default, adapter)| (default == language).then_some(adapter))
        })
        .or_else(|| {
            // The adapter named alone covers what it declares.
            let alone = config.adapter_for(intention)?;
            let adapter = codebase.adapter(alone)?;
            adapter.require_language(intention, language).ok()?;
            Some(alone)
        })?;
    Some(named)
}

/// The exception for `language` of the nearest folder above `file` that names it.
fn nearest_exception<'a>(
    exceptions: impl Iterator<Item = (&'a str, FileType, &'a str)>,
    file: &str,
    language: FileType,
) -> Option<&'a str> {
    exceptions
        .filter(|(folder, kind, _)| *kind == language && is_inside(file, folder))
        // A deeper folder has more names, so the longest folder is the nearest.
        .max_by_key(|(folder, _, _)| folder.len())
        .map(|(_, _, adapter)| adapter)
}

/// Whether the file is in the folder or below it, by whole names: `packages/ui` holds
/// `packages/ui/a.ts`, not `packages/uikit/a.ts`.
fn is_inside(file: &str, folder: &str) -> bool {
    file.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests;
