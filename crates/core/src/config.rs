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

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::time::Duration;

use serde::Deserialize;
use toml::Spanned;

use crate::adapter::{Adapter, RequestError};
use crate::toml_path::{a_value, intention_path, shape_error};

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

/// The adapter named for an intention, and where the configuration names it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Binding {
    adapter: String,
    line: usize,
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

// `expecting` keeps the name of this type out of the parser's messages.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, expecting = "a table with `adapter`")]
struct IntentionDocument {
    adapter: Spanned<String>,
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
            let adapter = table.into_inner().adapter;
            let line = line_of(source, &adapter.span());
            let adapter = adapter.into_inner();
            if !is_adapter_name(&adapter) {
                let path = intention_path(&name);
                return Err(ConfigError {
                    line: Some(line),
                    message: format!(
                        "`{path}.adapter` is `{adapter}`, which is not an adapter name: \
                         use letters, digits, `-`, `_` or `.`, not first, since the adapter is \
                         read from {FOLDER}/{ADAPTERS_FOLDER}/<adapter>.{ADAPTER_EXTENSION}"
                    ),
                });
            }
            intentions.insert(name, Binding { adapter, line });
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

    /// Each intention and the name of the adapter that serves it, in intention order.
    pub fn intentions(&self) -> impl Iterator<Item = (&str, &str)> {
        self.intentions
            .iter()
            .map(|(name, binding)| (name.as_str(), binding.adapter.as_str()))
    }

    /// The name of the adapter that serves the intention, if the configuration names one.
    #[must_use]
    pub fn adapter_for(&self, intention: &str) -> Option<&str> {
        self.intentions
            .get(intention)
            .map(|binding| binding.adapter.as_str())
    }

    /// The names of the adapters the configuration uses, each once, in name order.
    pub fn adapters(&self) -> impl Iterator<Item = &str> {
        self.intentions
            .values()
            .map(|binding| binding.adapter.as_str())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
    }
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
    /// The adapter named for an intention does not serve it.
    #[error("line {line}: {source}")]
    NotServed {
        /// The line of the configuration that names the adapter.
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
            let adapter = match adapters.get(&binding.adapter) {
                Some(adapter) => adapter,
                None => {
                    let Some(adapter) = given.remove(&binding.adapter) else {
                        return Err(AssembleError::Missing {
                            adapter: binding.adapter.clone(),
                            line: binding.line,
                        });
                    };
                    if adapter.name() != binding.adapter {
                        return Err(AssembleError::NameMismatch {
                            expected: binding.adapter.clone(),
                            found: adapter.name().to_owned(),
                        });
                    }
                    adapters.entry(binding.adapter.clone()).or_insert(adapter)
                }
            };
            // The capability check of the adapter, with no capability: only that it serves
            // the intention. What a request needs is checked when it is made.
            adapter
                .require(intention, &[])
                .map_err(|source| AssembleError::NotServed {
                    line: binding.line,
                    source,
                })?;
        }
        Ok(Self { config, adapters })
    }

    /// The configuration.
    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.config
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
