//! The configuration of a repository: which adapter serves which intention.
//!
//! The generic files of Codebase live in the folder [`FOLDER`] at the root of a repository: the
//! configuration [`CONFIG_FILE`], and one adapter per file in [`ADAPTERS_FOLDER`], named after
//! the adapter (`.codebase/adapters/oxlint.toml`). Swapping a provider is changing the
//! configuration, never the command. The core reads no file: the caller gives the text, and the
//! errors give the line so that the caller can name the file.
//!
//! ```toml
//! [intentions.lint]
//! adapter = "oxlint"
//!
//! # Optional: the limits of a provider's run, here at their defaults.
//! [limits]
//! timeout_seconds = 300
//! output_mib = 32
//! ```
//!
//! An intention can also be routed by the type of each file: a default adapter per language, and
//! exceptions per folder. For a file, the exception of the nearest folder that names its language
//! wins, then the default for its language, then the intention's own `adapter` when it declares
//! that language. The languages are those of [`FileType`]; each adapter named must declare the
//! language it is given ([`Codebase::assemble`] refuses it with its line), so that a file is
//! routed to at most one adapter and that adapter covers it. A folder is written from the root of
//! the repository, with `/` between names and no `.`, `..` or trailing `/`.
//!
//! ```toml
//! [intentions.lint.default]
//! rust = "clippy"
//! typescript = "oxlint"
//!
//! [intentions.lint.folders."packages/ui"]
//! typescript = "biome"
//! ```

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::time::Duration;

use serde::Deserialize;
use toml::Spanned;

use crate::adapter::{Adapter, RequestError};
use crate::filetype::FileType;
use crate::toml_path::{a_value, intention_path, shape_error, toml_key};

/// The folder, at the root of a repository, that holds the files of Codebase.
pub const FOLDER: &str = ".codebase";
/// The configuration file, in [`FOLDER`].
pub const CONFIG_FILE: &str = "config.toml";
/// The folder of the adapters, in [`FOLDER`]: one `<adapter>.toml` per adapter.
pub const ADAPTERS_FOLDER: &str = "adapters";
/// The extension of an adapter's file.
pub const ADAPTER_EXTENSION: &str = "toml";

/// A repository's configuration, parsed and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    intentions: BTreeMap<String, Binding>,
    limits: Limits,
}

/// The limits of a provider's run: past its timeout or its output limit, the run is stopped
/// and gives no result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    timeout_seconds: u64,
    output_mib: u64,
}

impl Limits {
    /// The timeout, in seconds, when the configuration sets none: long enough for a full lint
    /// of a large repository, short enough that a hung provider is noticed.
    pub const DEFAULT_TIMEOUT_SECONDS: u64 = 300;
    /// The output limit, in mebibytes, when the configuration sets none: far above what a
    /// linter prints for thousands of findings, far below what parsing it could not hold.
    pub const DEFAULT_OUTPUT_MIB: u64 = 32;
    /// The largest timeout the configuration accepts, in seconds: a day.
    pub const MAX_TIMEOUT_SECONDS: u64 = 86_400;
    /// The largest output limit the configuration accepts, in mebibytes.
    pub const MAX_OUTPUT_MIB: u64 = 4096;

    /// The limits with the timeout and the output limit brought into the given ranges, in
    /// seconds and in mebibytes: for a check whose limits a repository's configuration may move,
    /// but only so far.
    #[must_use]
    pub fn within(
        self,
        timeout_seconds: std::ops::RangeInclusive<u64>,
        output_mib: std::ops::RangeInclusive<u64>,
    ) -> Self {
        Self {
            timeout_seconds: self
                .timeout_seconds
                .clamp(*timeout_seconds.start(), *timeout_seconds.end()),
            output_mib: self
                .output_mib
                .clamp(*output_mib.start(), *output_mib.end()),
        }
    }

    /// How long a run may take.
    #[must_use]
    pub const fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_seconds)
    }

    /// The timeout in whole seconds, as the configuration writes it.
    #[must_use]
    pub const fn timeout_seconds(&self) -> u64 {
        self.timeout_seconds
    }

    /// The most bytes a run may print on stdout.
    #[must_use]
    pub const fn output_bytes(&self) -> u64 {
        self.output_mib * 1024 * 1024
    }

    /// The output limit in mebibytes, as the configuration writes it.
    #[must_use]
    pub const fn output_mib(&self) -> u64 {
        self.output_mib
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            timeout_seconds: Self::DEFAULT_TIMEOUT_SECONDS,
            output_mib: Self::DEFAULT_OUTPUT_MIB,
        }
    }
}

/// An adapter name, and the line where the configuration writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Named {
    adapter: String,
    line: usize,
}

/// What the configuration says of one intention.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Binding {
    /// The adapter the intention names alone, which `codebase lint` runs.
    adapter: Option<Named>,
    defaults: BTreeMap<FileType, Named>,
    folders: BTreeMap<String, Exceptions>,
}

/// The adapters one folder names, per language.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Exceptions {
    languages: BTreeMap<FileType, Named>,
}

/// Why a configuration is refused, with the line where the problem is when it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    line: Option<usize>,
    message: String,
}

impl ConfigError {
    /// The line of the problem, counted from 1, when the parser located it.
    #[must_use]
    pub const fn line(&self) -> Option<usize> {
        self.line
    }

    /// What is wrong, without the line.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(f, "line {line}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for ConfigError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(default)]
    intentions: BTreeMap<Spanned<String>, Spanned<IntentionDocument>>,
    #[serde(default)]
    limits: Option<LimitsDocument>,
}

// Any value, so that a limit of the wrong type or sign reaches the check that names its bounds.
#[derive(Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "a table with `timeout_seconds` or `output_mib`"
)]
struct LimitsDocument {
    timeout_seconds: Option<Spanned<toml::Value>>,
    output_mib: Option<Spanned<toml::Value>>,
}

/// The adapter name written for each language, with the lines of both.
type AdapterPerLanguage = BTreeMap<Spanned<String>, Spanned<String>>;

// `expecting` keeps the name of this type out of the parser's messages.
#[derive(Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "a table with `adapter`, `default` or `folders`"
)]
struct IntentionDocument {
    #[serde(default)]
    adapter: Option<Spanned<String>>,
    #[serde(default)]
    default: Option<AdapterPerLanguage>,
    #[serde(default)]
    folders: Option<BTreeMap<Spanned<String>, AdapterPerLanguage>>,
}

impl Config {
    /// Parses and checks a configuration from its TOML text.
    ///
    /// # Errors
    ///
    /// A [`ConfigError`] for text that is not TOML or not the shape of a configuration (unknown
    /// or missing field, wrong type), for a blank intention, or for an adapter name that cannot
    /// name a file of [`ADAPTERS_FOLDER`].
    pub fn parse(source: &str) -> Result<Self, ConfigError> {
        let document: Document = toml::from_str(source).map_err(|error| ConfigError {
            line: error.span().map(|span| line_of(source, &span)),
            message: shape_error(source, "`adapter`")
                .or_else(|| nested_folder_error(source))
                .unwrap_or_else(|| error.message().trim_end().to_owned()),
        })?;
        let mut intentions = BTreeMap::new();
        for (name, table) in document.intentions {
            let line = line_of(source, &name.span());
            let name = name.into_inner();
            if name.trim().is_empty() {
                return Err(ConfigError {
                    line: Some(line),
                    message: "`intentions` has an intention with a blank name".to_owned(),
                });
            }
            let path = intention_path(&name);
            let table = table.into_inner();
            let adapter = match table.adapter {
                Some(adapter) => Some(named(source, &format!("{path}.adapter"), adapter)?),
                None => None,
            };
            let mut defaults = BTreeMap::new();
            let default_path = format!("{path}.default");
            for (language, adapter) in table.default.unwrap_or_default() {
                let language = language_key(source, &default_path, &language)?;
                let adapter = named(source, &format!("{default_path}.{language}"), adapter)?;
                defaults.insert(language, adapter);
            }
            let mut folders = BTreeMap::new();
            for (folder, written) in table.folders.unwrap_or_default() {
                let folder_line = line_of(source, &folder.span());
                let folder = folder.into_inner();
                let folder_path = format!("{path}.folders.{}", toml_key(&folder));
                if let Some(problem) = folder_problem(&folder) {
                    return Err(ConfigError {
                        line: Some(folder_line),
                        message: format!("`{folder_path}` is not a folder: {problem}"),
                    });
                }
                if written.is_empty() {
                    return Err(ConfigError {
                        line: Some(folder_line),
                        message: format!(
                            "`{folder_path}` names no language: give an adapter per language, \
                             such as rust = \"clippy\""
                        ),
                    });
                }
                let mut languages = BTreeMap::new();
                for (language, adapter) in written {
                    let language = language_key(source, &folder_path, &language)?;
                    let adapter = named(source, &format!("{folder_path}.{language}"), adapter)?;
                    languages.insert(language, adapter);
                }
                folders.insert(folder, Exceptions { languages });
            }
            if adapter.is_none() && defaults.is_empty() && folders.is_empty() {
                return Err(ConfigError {
                    line: Some(line),
                    message: format!(
                        "`{path}` names no adapter: give `adapter`, or `default` and `folders` \
                         with an adapter per language"
                    ),
                });
            }
            intentions.insert(
                name,
                Binding {
                    adapter,
                    defaults,
                    folders,
                },
            );
        }
        let mut limits = Limits::default();
        if let Some(document) = document.limits {
            if let Some(value) = document.timeout_seconds {
                limits.timeout_seconds = limit(
                    source,
                    "timeout_seconds",
                    &value,
                    Limits::MAX_TIMEOUT_SECONDS,
                )?;
            }
            if let Some(value) = document.output_mib {
                limits.output_mib = limit(source, "output_mib", &value, Limits::MAX_OUTPUT_MIB)?;
            }
        }
        Ok(Self { intentions, limits })
    }

    /// The limits of a provider's run: those the configuration sets, the defaults otherwise.
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// Each intention that names an adapter alone and that adapter, in intention order.
    pub fn intentions(&self) -> impl Iterator<Item = (&str, &str)> {
        self.intentions.iter().filter_map(|(name, binding)| {
            binding
                .adapter
                .as_ref()
                .map(|named| (name.as_str(), named.adapter.as_str()))
        })
    }

    /// Every intention the configuration names, in name order, whether it names an adapter
    /// alone, defaults, exceptions or several of them.
    pub fn intention_names(&self) -> impl Iterator<Item = &str> {
        self.intentions.keys().map(String::as_str)
    }

    /// The name of the adapter the intention names alone, if it names one. It is what
    /// `codebase lint` runs; the defaults and exceptions are read by routing.
    #[must_use]
    pub fn adapter_for(&self, intention: &str) -> Option<&str> {
        self.intentions
            .get(intention)
            .and_then(|binding| binding.adapter.as_ref())
            .map(|named| named.adapter.as_str())
    }

    /// The default adapter of each language of the intention, in the order of the vocabulary.
    pub fn defaults(&self, intention: &str) -> impl Iterator<Item = (FileType, &str)> {
        self.intentions
            .get(intention)
            .into_iter()
            .flat_map(|binding| &binding.defaults)
            .map(|(language, named)| (*language, named.adapter.as_str()))
    }

    /// The exceptions of the intention as folder, language and adapter, in folder order and,
    /// within a folder, in the order of the vocabulary.
    pub fn exceptions(&self, intention: &str) -> impl Iterator<Item = (&str, FileType, &str)> {
        self.intentions
            .get(intention)
            .into_iter()
            .flat_map(|binding| &binding.folders)
            .flat_map(|(folder, exceptions)| {
                exceptions.languages.iter().map(move |(language, named)| {
                    (folder.as_str(), *language, named.adapter.as_str())
                })
            })
    }

    /// The names of the adapters the configuration uses, each once, in name order.
    pub fn adapters(&self) -> impl Iterator<Item = &str> {
        self.intentions
            .values()
            .flat_map(Binding::names)
            .map(|named| named.adapter.as_str())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
    }
}

impl Binding {
    /// Every adapter name the binding writes, with its line, in no set order.
    fn names(&self) -> impl Iterator<Item = &Named> {
        self.adapter.iter().chain(self.defaults.values()).chain(
            self.folders
                .values()
                .flat_map(|exceptions| exceptions.languages.values()),
        )
    }
}

/// The adapter of `named`, taken from `given` the first time it is used, checked to carry the
/// name it is used under.
fn fetch<'a>(
    adapters: &'a mut BTreeMap<String, Adapter>,
    given: &mut BTreeMap<String, Adapter>,
    named: &Named,
) -> Result<&'a Adapter, AssembleError> {
    let missing = || AssembleError::Missing {
        adapter: named.adapter.clone(),
        line: named.line,
    };
    if !adapters.contains_key(&named.adapter) {
        let adapter = given.remove(&named.adapter).ok_or_else(missing)?;
        if adapter.name() != named.adapter {
            return Err(AssembleError::NameMismatch {
                expected: named.adapter.clone(),
                found: adapter.name().to_owned(),
            });
        }
        adapters.insert(named.adapter.clone(), adapter);
    }
    adapters.get(&named.adapter).ok_or_else(missing)
}

/// A configuration together with the adapters it names, checked against each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Codebase {
    config: Config,
    adapters: BTreeMap<String, Adapter>,
}

/// Why a configuration and its adapters do not fit together.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AssembleError {
    /// The configuration names an adapter that was not given.
    #[error(
        "line {line}: the adapter `{adapter}` is not found: add it as \
         {FOLDER}/{ADAPTERS_FOLDER}/{adapter}.{ADAPTER_EXTENSION}"
    )]
    Missing {
        /// The adapter's name, as the configuration writes it.
        adapter: String,
        /// The line of the configuration that names it.
        line: usize,
    },
    /// The adapter given under a name declares another name.
    #[error(
        "the adapter file `{expected}.{ADAPTER_EXTENSION}` declares the name `{found}`: \
         rename the file or the adapter so that they match"
    )]
    NameMismatch {
        /// The name the configuration uses, which names the file.
        expected: String,
        /// The name the adapter declares.
        found: String,
    },
    /// The adapter named for an intention does not serve it: it declares no such intention, or
    /// it does not declare the language the configuration gives it.
    #[error("line {line}: {source}")]
    NotServed {
        /// The line of the adapter's name in the configuration, which is the value of a
        /// language, not the language's own key.
        line: usize,
        /// The adapter's refusal.
        source: RequestError,
    },
}

impl Codebase {
    /// Checks that every adapter the configuration names is given, under its own name, and
    /// serves the intention it is named for. Adapters the configuration does not name are left
    /// out.
    ///
    /// # Errors
    ///
    /// [`AssembleError`] for the first adapter that is missing, misnamed or does not serve its
    /// intention.
    pub fn assemble(
        config: Config,
        mut given: BTreeMap<String, Adapter>,
    ) -> Result<Self, AssembleError> {
        let mut adapters = BTreeMap::new();
        for (intention, binding) in &config.intentions {
            let languages = binding
                .folders
                .values()
                .flat_map(|exceptions| &exceptions.languages);
            let uses = binding
                .adapter
                .iter()
                .map(|named| (named, None))
                .chain(
                    binding
                        .defaults
                        .iter()
                        .map(|(language, named)| (named, Some(*language))),
                )
                .chain(languages.map(|(language, named)| (named, Some(*language))));
            for (named, language) in uses {
                let adapter = fetch(&mut adapters, &mut given, named)?;
                // The check of the adapter, with no capability: only that it serves the
                // intention, and declares the language it is given. What a request needs is
                // checked when it is made.
                match language {
                    None => adapter.require(intention, &[]).map(drop),
                    Some(language) => adapter.require_language(intention, language),
                }
                .map_err(|source| AssembleError::NotServed {
                    line: named.line,
                    source,
                })?;
            }
        }
        Ok(Self { config, adapters })
    }

    /// The configuration.
    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.config
    }

    /// The adapter of that name, if the configuration uses it.
    #[must_use]
    pub fn adapter(&self, name: &str) -> Option<&Adapter> {
        self.adapters.get(name)
    }

    /// The adapter that serves the intention, if the configuration names one. A request still
    /// goes through [`Adapter::require`] for the capabilities it needs.
    #[must_use]
    pub fn adapter_for(&self, intention: &str) -> Option<&Adapter> {
        self.config
            .adapter_for(intention)
            .and_then(|name| self.adapters.get(name))
    }
}

/// An adapter name of the configuration at `path`, checked to be one.
fn named(source: &str, path: &str, adapter: Spanned<String>) -> Result<Named, ConfigError> {
    let line = line_of(source, &adapter.span());
    let adapter = adapter.into_inner();
    if is_adapter_name(&adapter) {
        return Ok(Named { adapter, line });
    }
    Err(ConfigError {
        line: Some(line),
        message: format!(
            "`{path}` is `{adapter}`, which is not an adapter name: \
             use letters, digits, `-`, `_` or `.`, not first, since the adapter is \
             read from {FOLDER}/{ADAPTERS_FOLDER}/<adapter>.{ADAPTER_EXTENSION}"
        ),
    })
}

/// A message for a folder of an exception written as nested tables, such as
/// `[intentions.lint.folders.packages.ui]`, which TOML reads as the folder `packages` with a
/// language `ui`: the parser only says "expected a string". `None` when the text is not TOML or
/// has no such folder, so the parser's own message stands.
fn nested_folder_error(source: &str) -> Option<String> {
    let table: toml::Table = toml::from_str(source).ok()?;
    table
        .get("intentions")?
        .as_table()?
        .iter()
        .find_map(|(intention, value)| {
            let folders = value.as_table()?.get("folders")?.as_table()?;
            folders.iter().find_map(|(folder, languages)| {
                let mut names = vec![folder.as_str()];
                let mut inner = languages.as_table()?;
                while let Some((name, deeper)) = inner.iter().find(|(_, value)| value.is_table()) {
                    names.push(name);
                    inner = deeper.as_table()?;
                }
                (names.len() > 1).then(|| {
                    let nested = format!(
                        "{}.folders.{}",
                        intention_path(intention),
                        names
                            .iter()
                            .map(|name| toml_key(name))
                            .collect::<Vec<_>>()
                            .join(".")
                    );
                    format!(
                        "`{nested}` is a nested table, but a folder is one key: quote the whole \
                         path, as [{}.folders.{}] with an adapter per language",
                        intention_path(intention),
                        toml_key(&names.join("/"))
                    )
                })
            })
        })
}

/// The language a key of `table` (the path of a `default` or a folder) names.
fn language_key(
    source: &str,
    table: &str,
    language: &Spanned<String>,
) -> Result<FileType, ConfigError> {
    FileType::from_name(language.get_ref()).ok_or_else(|| ConfigError {
        line: Some(line_of(source, &language.span())),
        message: format!(
            "`{table}` has the unknown language `{}`: use one of {}",
            language.get_ref(),
            FileType::ALL
                .iter()
                .map(|known| format!("`{known}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    })
}

/// Why a folder of an exception cannot name a folder of the repository, if it cannot: it is
/// written from the root, with `/`, and each name is a real one.
fn folder_problem(folder: &str) -> Option<&'static str> {
    if folder.trim().is_empty() {
        return Some("it is blank");
    }
    if folder.contains('\\') {
        return Some("write it with `/` between folder names, not `\\`");
    }
    if folder.starts_with('/') || folder.ends_with('/') {
        return Some("write it from the root of the repository, with no `/` at either end");
    }
    if folder
        .split('/')
        .any(|part| part.trim().is_empty() || part == "." || part == "..")
    {
        return Some("it has an empty, `.` or `..` name: use the folder's real path");
    }
    None
}

/// Whether the name can name a file of the adapters' folder on every system: no separator, no
/// parent, no hidden file, nothing a shell or Windows reads otherwise.
fn is_adapter_name(name: &str) -> bool {
    !name.starts_with('.')
        && !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A limit of `[limits]`, checked to lie between 1 and `max`.
fn limit(
    source: &str,
    key: &str,
    value: &Spanned<toml::Value>,
    max: u64,
) -> Result<u64, ConfigError> {
    let value_ref = value.get_ref();
    let found = if let toml::Value::Integer(number) = value_ref {
        match u64::try_from(*number) {
            Ok(number) if (1..=max).contains(&number) => return Ok(number),
            Ok(_) | Err(_) => number.to_string(),
        }
    } else {
        a_value(value_ref)
    };
    Err(ConfigError {
        line: Some(line_of(source, &value.span())),
        message: format!("`limits.{key}` is {found}, but it must be an integer from 1 to {max}"),
    })
}

/// The line, counted from 1, where a byte offset of the source falls.
fn line_of(source: &str, span: &Range<usize>) -> usize {
    source
        .get(..span.start)
        .map_or(0, |before| before.matches('\n').count())
        + 1
}

#[cfg(test)]
mod tests;
