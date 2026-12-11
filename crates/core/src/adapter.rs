//! Adapters: how an intention reaches a provider, declared as data.
//!
//! The core runs no tool itself. An adapter is a TOML document that names a provider, the
//! intentions it serves, the external executable and arguments that invoke it, the format of what
//! it prints, and the capabilities it declares for each intention. Swapping a provider is changing
//! that document, never the code. A capability that is not declared is never assumed:
//! [`Adapter::require`] refuses the request before any provider runs.
//!
//! ```toml
//! name = "oxlint"
//! provider = "oxlint"
//! executable = "oxlint"
//!
//! [intentions.lint]
//! output = "sarif"
//! capabilities = ["check", "fix", "files", "position", "rule"]
//! check = ["--format=sarif"]
//! fix = ["--fix"]
//! languages = ["typescript", "javascript"]
//! ```
//!
//! `output` names the dialect of what the provider prints: the exact shape, not only its syntax
//! ([`OutputFormat`]). Each dialect has one reader in [`crate::output`], so a provider whose
//! JSON is not one of the dialects is read only once a dialect and its reader are added for it.
//!
//! `languages` is what the adapter covers for the intention, in the vocabulary of
//! [`FileType`]; routing sends a file to an adapter only if it declares the file's language
//! ([`Adapter::require_language`]). Without it, the adapter covers no language.
//!
//! `scope` is the tool's own scope, separate from the intention's: a [`Scope::Workspace`] tool
//! (the default) checks the whole workspace in one run and gets no file list, as
//! `cargo clippy --workspace` does; a [`Scope::Files`] tool gets the files it is routed, all in
//! one run (or, when the command line would pass the budget of the system, in as few batches as
//! fit: the command, not the adapter, decides), where the adapter puts the argument `{files}` in
//! `check`. A file-scoped adapter declares the capability `files`, holds `{files}` once as a whole argument, and puts the
//! argument `--` right before it, so that a file named like an option is not read as one. The
//! routed files reach its `fix` the same way, appended after the arguments: `fix` has no
//! placeholder and must end with `--`:
//!
//! ```toml
//! [intentions.lint]
//! output = "sarif"
//! capabilities = ["check", "files"]
//! scope = "files"
//! check = ["--format=sarif", "--", "{files}"]
//! languages = ["typescript"]
//! ```
//! (with the capability `fix`, `fix = ["--write", "--"]` would follow.) A formatter adapter must
//! also keep the files its `check` reports and the files its `fix` writes the same: Codebase
//! runs the `check` on the routed files before a `fix` and refuses when a file outside them
//! would change, which only holds if both modes walk the same files (as rustfmt's do, through
//! the `mod` declarations).
//!
//! A provider's arguments are reached only through the [`Granted`] intention that
//! [`Adapter::require`] returns once it has checked the capabilities a request needs:
//!
//! ```
//! use codebase_core::adapter::{Adapter, Capability};
//!
//! let adapter = Adapter::parse(
//!     "name = \"oxlint\"\nprovider = \"oxlint\"\nexecutable = \"oxlint\"\n\n\
//!      [intentions.lint]\noutput = \"sarif\"\ncapabilities = [\"check\"]\ncheck = [\"--format=sarif\"]\n",
//! )?;
//! let lint = adapter.require("lint", &[Capability::Check])?;
//! assert_eq!(lint.check_args(), Some(&["--format=sarif".to_owned()][..]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! What [`Adapter::intention`] gives describes the intention but holds no arguments, so a caller
//! that skips the check cannot invoke the provider:
//!
//! ```compile_fail,E0599
//! use codebase_core::adapter::Adapter;
//!
//! let adapter = Adapter::parse(
//!     "name = \"oxlint\"\nprovider = \"oxlint\"\nexecutable = \"oxlint\"\n\n\
//!      [intentions.lint]\noutput = \"sarif\"\ncapabilities = [\"check\"]\ncheck = [\"--format=sarif\"]\n",
//! )?;
//! let lint = adapter.intention("lint").ok_or("not served")?;
//! assert_eq!(lint.check_args(), Some(&["--format=sarif".to_owned()][..]));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;

use crate::filetype::FileType;
use crate::toml_path::{intention_path, shape_error};

/// An adapter, parsed from its TOML document and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    name: String,
    provider: String,
    executable: String,
    version: Option<Vec<String>>,
    intentions: BTreeMap<String, Intention>,
}

/// What an adapter declares for one intention it serves. It holds no arguments: those come
/// only with a [`Granted`] intention, from [`Adapter::require`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intention {
    output: OutputFormat,
    capabilities: BTreeSet<Capability>,
    check: Option<Vec<String>>,
    fix: Option<Vec<String>>,
    unsafe_fix: Option<Vec<String>>,
    languages: BTreeSet<FileType>,
    scope: Scope,
}

/// An intention the adapter serves, granted by [`Adapter::require`] once it has checked the
/// capabilities a request needs. It is the only way to the arguments that invoke the provider,
/// so no provider runs for an intention that skipped the check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Granted<'a> {
    intention: &'a Intention,
}

/// The argument of `check` that stands for the files a file-scoped tool is given.
pub const FILES_PLACEHOLDER: &str = "{files}";

/// The argument that ends a tool's options: the files follow it.
const END_OF_OPTIONS: &str = "--";

/// How much of the workspace one run of a provider covers, declared by its adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scope {
    /// One run checks the whole workspace and takes no file list.
    Workspace,
    /// One run checks the files it is given.
    Files,
}

impl Scope {
    /// Every scope, in the order of the TOML vocabulary.
    pub const ALL: [Self; 2] = [Self::Workspace, Self::Files];

    /// The name the TOML document uses.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Files => "files",
        }
    }

    /// The scope a vocabulary name stands for.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scope| scope.as_str() == name)
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a provider can do for an intention, as its adapter declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// Reports findings without changing anything (the `check` arguments).
    Check,
    /// Changes the files to resolve what it can (the `fix` arguments).
    Fix,
    /// Accepts an explicit list of files instead of its own discovery.
    Files,
    /// Gives a line and a column for each finding.
    Position,
    /// Names the rule behind each finding.
    Rule,
}

impl Capability {
    /// The name the TOML document uses.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Fix => "fix",
            Self::Files => "files",
            Self::Position => "position",
            Self::Rule => "rule",
        }
    }
}

impl Capability {
    /// Every capability, in the order of the TOML vocabulary.
    pub const ALL: [Self; 5] = [
        Self::Check,
        Self::Fix,
        Self::Files,
        Self::Position,
        Self::Rule,
    ];

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|capability| capability.as_str() == name)
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The dialect of what the provider prints: the exact shape of its output, which fixes the one
/// reader that makes sense of it. A syntax alone (`json`) is not a dialect: two providers' JSON
/// share nothing but its punctuation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutputFormat {
    /// Codebase's own JSON document, which the stand-in providers of the tests print.
    CodebaseJson,
    /// Codebase's own tab-separated records, one finding per line.
    CodebaseLines,
    /// A SARIF 2.1.0 log.
    Sarif,
    /// Cargo's `--message-format=json`, as `cargo clippy` prints it: one JSON message per line.
    CargoJson,
    /// The JSON report of gitleaks, a secret scanner: one array, a record per leak. Its reader
    /// never takes a secret's value from it.
    GitleaksJson,
    /// The text diff that `rustfmt --check -v` prints for the files it would change.
    RustfmtDiff,
}

impl OutputFormat {
    /// The name the TOML document uses.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CodebaseJson => "codebase-json",
            Self::CodebaseLines => "codebase-lines",
            Self::Sarif => "sarif",
            Self::CargoJson => "cargo-json",
            Self::GitleaksJson => "gitleaks-json",
            Self::RustfmtDiff => "rustfmt-diff",
        }
    }
}

impl OutputFormat {
    /// Every dialect, in the order of the TOML vocabulary.
    pub const ALL: [Self; 6] = [
        Self::CodebaseJson,
        Self::CodebaseLines,
        Self::Sarif,
        Self::CargoJson,
        Self::GitleaksJson,
        Self::RustfmtDiff,
    ];

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.as_str() == name)
    }
}

impl fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why an adapter document is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AdapterError {
    /// Not TOML, or not the shape of an adapter: an unknown or missing field, a value of the
    /// wrong type. The message is the parser's, which names the field and shows where it is.
    #[error("the adapter is not valid: {0}")]
    Syntax(String),
    /// The shape is right but a field breaks a rule of adapters.
    #[error("adapter `{adapter}`: field `{field}` {problem}")]
    Invalid {
        /// The adapter's name, as written.
        adapter: String,
        /// The path of the field, such as `intentions.lint.fix`, with an intention name that is
        /// not a bare key quoted as TOML quotes it: `intentions."lint.x".fix`.
        field: String,
        /// What is wrong, and what to do.
        problem: String,
    },
}

/// Why a request is refused before any provider runs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RequestError {
    /// The adapter does not serve the intention at all.
    #[error(
        "adapter `{adapter}` does not serve the intention `{intention}` (it serves {served}): \
         choose a provider whose adapter serves `{intention}`"
    )]
    IntentionNotServed {
        /// The adapter's name.
        adapter: String,
        /// The intention asked for.
        intention: String,
        /// The intentions the adapter serves, quoted and joined.
        served: String,
    },
    /// The adapter serves the intention but does not declare every capability it needs.
    #[error(
        "adapter `{adapter}` does not declare {} for the intention `{intention}`: \
         run `{intention}` without {}, or choose a provider whose adapter declares {}",
        capabilities_phrase(missing),
        if missing.len() == 1 { "it" } else { "them" },
        if missing.len() == 1 { "it" } else { "them" }
    )]
    CapabilityMissing {
        /// The adapter's name.
        adapter: String,
        /// The intention asked for.
        intention: String,
        /// The capabilities needed and not declared, never empty.
        missing: Vec<Capability>,
    },
    /// The adapter serves the intention but does not declare the language of the files it is
    /// asked to cover.
    #[error(
        "adapter `{adapter}` does not declare the language `{language}` for the intention \
         `{intention}` (it {declared}): choose an adapter that declares `{language}`, or add it \
         to `languages` in the adapter"
    )]
    LanguageNotDeclared {
        /// The adapter's name.
        adapter: String,
        /// The intention asked for.
        intention: String,
        /// The language asked for.
        language: FileType,
        /// What the adapter declares for the intention: `declares no language`, or
        /// `declares` and the languages, quoted.
        declared: String,
    },
}

/// The document as written, before its values and the rules that span fields are checked.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    name: String,
    provider: String,
    executable: String,
    #[serde(default)]
    version: Option<Vec<String>>,
    intentions: BTreeMap<String, IntentionDocument>,
}

// `expecting` keeps the name of this type out of the parser's messages.
#[derive(Deserialize)]
#[serde(
    deny_unknown_fields,
    expecting = "a table with `output` and `capabilities`"
)]
struct IntentionDocument {
    output: String,
    capabilities: Vec<String>,
    #[serde(default)]
    check: Option<Vec<String>>,
    #[serde(default)]
    fix: Option<Vec<String>>,
    #[serde(default, rename = "unsafe-fix")]
    unsafe_fix: Option<Vec<String>>,
    #[serde(default)]
    languages: Vec<String>,
    #[serde(default)]
    scope: Option<String>,
}

impl Adapter {
    /// Parses and checks an adapter from its TOML text. The core reads no file: the caller
    /// gives the text.
    ///
    /// # Errors
    ///
    /// [`AdapterError::Syntax`] for text that is not an adapter (unknown field, missing field,
    /// wrong type), [`AdapterError::Invalid`] for a blank name, provider or executable, no
    /// intention, an unknown capability or output format, or a `check` or `fix` capability
    /// declared without its arguments, with empty arguments, with a blank argument, or
    /// arguments without their capability.
    pub fn parse(source: &str) -> Result<Self, AdapterError> {
        let document: Document = toml::from_str(source).map_err(|error| {
            AdapterError::Syntax(
                shape_error(source, "`output` and `capabilities`")
                    .unwrap_or_else(|| error.to_string()),
            )
        })?;
        let invalid = |field: &str, problem: &str| AdapterError::Invalid {
            adapter: document.name.clone(),
            field: field.to_owned(),
            problem: problem.to_owned(),
        };
        for (field, value) in [
            ("name", &document.name),
            ("provider", &document.provider),
            ("executable", &document.executable),
        ] {
            if value.trim().is_empty() {
                return Err(invalid(field, "is blank: give it a value"));
            }
        }
        if let Some(version) = &document.version {
            if version.is_empty() {
                return Err(invalid(
                    "version",
                    "is empty: give the arguments with which the executable prints the \
                     provider's version, or remove the field",
                ));
            }
            if let Some(position) = version.iter().position(|arg| arg.trim().is_empty()) {
                return Err(invalid(
                    "version",
                    &format!(
                        "has a blank argument at position {}: remove it or give it a value",
                        position + 1
                    ),
                ));
            }
        }
        if document.intentions.is_empty() {
            return Err(invalid(
                "intentions",
                "declares no intention: add a table such as [intentions.lint]",
            ));
        }
        let mut intentions = BTreeMap::new();
        for (name, written) in document.intentions {
            if name.trim().is_empty() {
                return Err(invalid("intentions", "has an intention with a blank name"));
            }
            let path = intention_path(&name);
            let output = OutputFormat::from_name(&written.output).ok_or_else(|| {
                let dialects = quoted(OutputFormat::ALL.iter().map(|format| format.as_str()));
                let problem = if matches!(written.output.as_str(), "json" | "lines") {
                    format!(
                        "has the format `{}`, which names a syntax and not the shape a provider \
                         prints: use one of the dialects {dialects}",
                        written.output
                    )
                } else {
                    format!(
                        "has the unknown dialect `{}`: use one of {dialects}",
                        written.output
                    )
                };
                invalid(&format!("{path}.output"), &problem)
            })?;
            let mut capabilities = BTreeSet::new();
            for capability in &written.capabilities {
                let known = Capability::from_name(capability).ok_or_else(|| {
                    invalid(
                        &format!("{path}.capabilities"),
                        &format!(
                            "has the unknown capability `{capability}`: use one of {}",
                            quoted(Capability::ALL.iter().map(|known| known.as_str()))
                        ),
                    )
                })?;
                capabilities.insert(known);
            }
            let mut languages = BTreeSet::new();
            for language in &written.languages {
                let known = FileType::from_name(language).ok_or_else(|| {
                    invalid(
                        &format!("{path}.languages"),
                        &format!(
                            "has the unknown language `{language}`: use one of {}",
                            quoted(FileType::ALL.iter().map(|known| known.as_str()))
                        ),
                    )
                })?;
                languages.insert(known);
            }
            let scope = match &written.scope {
                None => Scope::Workspace,
                Some(name) => Scope::from_name(name).ok_or_else(|| {
                    invalid(
                        &format!("{path}.scope"),
                        &format!(
                            "has the unknown scope `{name}`: use one of {}",
                            quoted(Scope::ALL.iter().map(|known| known.as_str()))
                        ),
                    )
                })?,
            };
            check_scope(&path, scope, &capabilities, &written, &invalid)?;
            for (capability, args) in [
                (Capability::Check, &written.check),
                (Capability::Fix, &written.fix),
            ] {
                let field = format!("{path}.{capability}");
                match (capabilities.contains(&capability), args.is_some()) {
                    (true, false) => {
                        return Err(invalid(
                            &field,
                            &format!(
                                "is missing: the capability `{capability}` is declared, \
                                 so give the arguments that invoke it"
                            ),
                        ));
                    }
                    (false, true) => {
                        return Err(invalid(
                            &field,
                            &format!(
                                "is given but the capability `{capability}` is not declared: \
                                 add it to `capabilities`, or remove the field"
                            ),
                        ));
                    }
                    (true, true) if args.as_ref().is_some_and(Vec::is_empty) => {
                        return Err(invalid(
                            &field,
                            "is empty: give the arguments that invoke the provider",
                        ));
                    }
                    (true, true) | (false, false) => {}
                }
                // A blank argument would reach the provider as an empty word.
                if let Some(position) = args.iter().flatten().position(|arg| arg.trim().is_empty())
                {
                    return Err(invalid(
                        &field,
                        &format!(
                            "has a blank argument at position {}: remove it or give it a value",
                            position + 1
                        ),
                    ));
                }
            }
            // The unsafe level is arguments added to `fix`: it makes no sense without it.
            if let Some(args) = &written.unsafe_fix {
                let field = format!("{path}.unsafe-fix");
                if written.fix.is_none() {
                    return Err(invalid(
                        &field,
                        "is given but the intention has no `fix`: the unsafe level adds \
                         arguments to it",
                    ));
                }
                if args.is_empty() {
                    return Err(invalid(
                        &field,
                        "is empty: give the arguments that add the tool's unsafe level to `fix`",
                    ));
                }
                if let Some(position) = args.iter().position(|arg| arg.trim().is_empty()) {
                    return Err(invalid(
                        &field,
                        &format!(
                            "has a blank argument at position {}: remove it or give it a value",
                            position + 1
                        ),
                    ));
                }
            }
            intentions.insert(
                name,
                Intention {
                    output,
                    capabilities,
                    check: written.check,
                    fix: written.fix,
                    unsafe_fix: written.unsafe_fix,
                    languages,
                    scope,
                },
            );
        }
        Ok(Self {
            name: document.name,
            provider: document.provider,
            executable: document.executable,
            version: document.version,
            intentions,
        })
    }

    /// The adapter's own name; several adapters may drive one provider.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The tool the adapter drives.
    #[must_use]
    pub fn provider(&self) -> &str {
        &self.provider
    }

    /// The external executable that invokes the provider.
    #[must_use]
    pub fn executable(&self) -> &str {
        &self.executable
    }

    /// The arguments with which the executable prints the provider's version (`["clippy",
    /// "--version"]` for `cargo`), when the adapter declares them. The rule map is written for
    /// versions of a tool: without them no central rule name can be given.
    #[must_use]
    pub fn version_args(&self) -> Option<&[String]> {
        self.version.as_deref()
    }

    /// The intentions the adapter serves, in name order.
    pub fn intentions(&self) -> impl Iterator<Item = &str> {
        self.intentions.keys().map(String::as_str)
    }

    /// What the adapter declares for an intention, if it serves it, without its arguments: a
    /// request goes through [`Adapter::require`].
    #[must_use]
    pub fn intention(&self, name: &str) -> Option<&Intention> {
        self.intentions.get(name)
    }

    /// Checks, before any provider runs, that the adapter serves the intention and declares
    /// every capability the request needs, and grants the intention: the only way to the
    /// arguments that invoke the provider.
    ///
    /// # Errors
    ///
    /// [`RequestError::IntentionNotServed`] or [`RequestError::CapabilityMissing`], whose
    /// message names the adapter, the intention and what is missing, and says what to do.
    pub fn require(
        &self,
        intention: &str,
        needed: &[Capability],
    ) -> Result<Granted<'_>, RequestError> {
        let Some(served) = self.intentions.get(intention) else {
            return Err(RequestError::IntentionNotServed {
                adapter: self.name.clone(),
                intention: intention.to_owned(),
                served: quoted(self.intentions()),
            });
        };
        let missing: Vec<Capability> = needed
            .iter()
            .copied()
            .filter(|capability| !served.declares(*capability))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if missing.is_empty() {
            Ok(Granted { intention: served })
        } else {
            Err(RequestError::CapabilityMissing {
                adapter: self.name.clone(),
                intention: intention.to_owned(),
                missing,
            })
        }
    }

    /// Checks that the adapter serves the intention and declares the language, so that no file
    /// is routed to an adapter that does not cover it.
    ///
    /// # Errors
    ///
    /// [`RequestError::IntentionNotServed`] or [`RequestError::LanguageNotDeclared`], whose
    /// message names the adapter, the intention and the language.
    pub fn require_language(
        &self,
        intention: &str,
        language: FileType,
    ) -> Result<(), RequestError> {
        let served = self
            .require(intention, &[])
            .map(|granted| granted.intention)?;
        if served.covers(language) {
            return Ok(());
        }
        let declared = if served.languages.is_empty() {
            "declares no language".to_owned()
        } else {
            format!(
                "declares {}",
                quoted(served.languages().map(FileType::as_str))
            )
        };
        Err(RequestError::LanguageNotDeclared {
            adapter: self.name.clone(),
            intention: intention.to_owned(),
            language,
            declared,
        })
    }
}

impl Intention {
    /// The languages the adapter declares for this intention, in the order of the vocabulary.
    /// An adapter that declares none covers no file when files are routed by type.
    pub fn languages(&self) -> impl Iterator<Item = FileType> + '_ {
        self.languages.iter().copied()
    }

    /// Whether the adapter declares the language for this intention.
    #[must_use]
    pub fn covers(&self, language: FileType) -> bool {
        self.languages.contains(&language)
    }

    /// The format of what the provider prints for this intention.
    #[must_use]
    pub const fn output(&self) -> OutputFormat {
        self.output
    }

    /// How much of the workspace one run of the provider covers for this intention.
    #[must_use]
    pub const fn scope(&self) -> Scope {
        self.scope
    }

    /// Whether the adapter declares the capability for this intention.
    #[must_use]
    pub fn declares(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    /// The capabilities declared for this intention, in a stable order.
    pub fn capabilities(&self) -> impl Iterator<Item = Capability> + '_ {
        self.capabilities.iter().copied()
    }
}

impl<'a> Granted<'a> {
    /// What the adapter declares for the granted intention.
    #[must_use]
    pub const fn intention(&self) -> &'a Intention {
        self.intention
    }

    /// The format of what the provider prints for this intention.
    #[must_use]
    pub const fn output(&self) -> OutputFormat {
        self.intention.output
    }

    /// Whether the adapter declares the capability for this intention.
    #[must_use]
    pub fn declares(&self, capability: Capability) -> bool {
        self.intention.declares(capability)
    }

    /// How much of the workspace one run of the provider covers.
    #[must_use]
    pub const fn scope(&self) -> Scope {
        self.intention.scope
    }

    /// The arguments that make the provider check, present exactly when `check` is declared,
    /// never empty and never with a blank argument. For a file-scoped adapter they still hold
    /// the placeholder `{files}`: [`Granted::check_args_for`] gives what to run.
    #[must_use]
    pub fn check_args(&self) -> Option<&'a [String]> {
        self.intention.check.as_deref()
    }

    /// The arguments to run the provider with for `files`: the `check` arguments, and for a
    /// file-scoped adapter the placeholder replaced by the files, one argument each, in the
    /// order given. A workspace-scoped provider gets no file list, whatever `files` holds.
    /// `None` when `check` is not declared.
    #[must_use]
    pub fn check_args_for(&self, files: &[String]) -> Option<Vec<String>> {
        let args = self.intention.check.as_deref()?;
        Some(match self.intention.scope {
            Scope::Workspace => args.to_vec(),
            Scope::Files => args
                .iter()
                .flat_map(|arg| {
                    if arg == FILES_PLACEHOLDER {
                        files.to_vec()
                    } else {
                        vec![arg.clone()]
                    }
                })
                .collect(),
        })
    }

    /// The arguments that make the provider fix, present exactly when `fix` is declared,
    /// never empty and never with a blank argument.
    #[must_use]
    pub fn fix_args(&self) -> Option<&'a [String]> {
        self.intention.fix.as_deref()
    }

    /// The arguments that add the tool's unsafe level to `fix` (`unsafe-fix`), when the adapter
    /// declares one: a tool that has no unsafe level to opt into declares none.
    #[must_use]
    pub fn unsafe_fix_args(&self) -> Option<&'a [String]> {
        self.intention.unsafe_fix.as_deref()
    }
}

/// Checks the scope of an intention against its capabilities and its arguments.
fn check_scope(
    path: &str,
    scope: Scope,
    capabilities: &BTreeSet<Capability>,
    written: &IntentionDocument,
    invalid: &dyn Fn(&str, &str) -> AdapterError,
) -> Result<(), AdapterError> {
    let mentions = |args: &Option<Vec<String>>| {
        args.iter()
            .flatten()
            .any(|arg| arg.contains(FILES_PLACEHOLDER))
    };
    if mentions(&written.fix) {
        return Err(invalid(
            &format!("{path}.fix"),
            &format!(
                "holds `{FILES_PLACEHOLDER}`, which only `check` of a file-scoped adapter uses"
            ),
        ));
    }
    match scope {
        Scope::Workspace => {
            if mentions(&written.check) {
                return Err(invalid(
                    &format!("{path}.check"),
                    &format!(
                        "holds `{FILES_PLACEHOLDER}` but the scope is `workspace`: \
                         set `scope = \"files\"`, or remove the argument"
                    ),
                ));
            }
        }
        Scope::Files => {
            let field = format!("{path}.scope");
            if !capabilities.contains(&Capability::Files) {
                return Err(invalid(
                    &field,
                    "is `files` but the capability `files` is not declared: add it to \
                     `capabilities`, or use the scope `workspace`",
                ));
            }
            let Some(args) = &written.check else {
                return Err(invalid(
                    &field,
                    &format!(
                        "is `files` but `check` is not given: give the arguments that invoke \
                         the provider, with `{FILES_PLACEHOLDER}` where the files go"
                    ),
                ));
            };
            let at: Vec<usize> = args
                .iter()
                .enumerate()
                .filter(|(_, arg)| arg.as_str() == FILES_PLACEHOLDER)
                .map(|(position, _)| position)
                .collect();
            let [position] = at[..] else {
                return Err(invalid(
                    &format!("{path}.check"),
                    &format!(
                        "must hold `{FILES_PLACEHOLDER}` once, as a whole argument, since the \
                         scope is `files`"
                    ),
                ));
            };
            if args
                .iter()
                .any(|arg| arg != FILES_PLACEHOLDER && arg.contains(FILES_PLACEHOLDER))
            {
                return Err(invalid(
                    &format!("{path}.check"),
                    &format!(
                        "holds `{FILES_PLACEHOLDER}` inside an argument: it must be a whole argument"
                    ),
                ));
            }
            if let Some(fix) = &written.fix
                && fix.last().map(String::as_str) != Some(END_OF_OPTIONS)
            {
                return Err(invalid(
                    &format!("{path}.fix"),
                    &format!(
                        "must end with `{END_OF_OPTIONS}`: the routed files follow its \
                         arguments, and a file named like an option must not be read as one"
                    ),
                ));
            }
            if position == 0 || args.get(position - 1).map(String::as_str) != Some(END_OF_OPTIONS) {
                return Err(invalid(
                    &format!("{path}.check"),
                    &format!(
                        "must put `{END_OF_OPTIONS}` right before `{FILES_PLACEHOLDER}`, so \
                         that a file named like an option is not read as one"
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn capabilities_phrase(capabilities: &[Capability]) -> String {
    let names = quoted(capabilities.iter().map(|capability| capability.as_str()));
    if capabilities.len() == 1 {
        format!("the capability {names}")
    } else {
        format!("the capabilities {names}")
    }
}

fn quoted<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names
        .map(|name| format!("`{name}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests;
