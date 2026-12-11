//! The secrets intention: a secret scanner run on the staged files, and what Codebase says of
//! what it found. This crate does no I/O: it declares the scanner's adapter, writes the
//! configuration Codebase gives it, builds its arguments, and turns what the core read of its
//! report into findings. The binary runs the scanner, through the same runner as every provider.
//!
//! The first adapter drives gitleaks 8.30.1 (decision of the owner on CB-77). Its conditions,
//! from spike 04 and spike 12:
//!
//! - **The configuration is Codebase's** ([`CONFIGURATION`]). gitleaks loads the scanned
//!   repository's own `.gitleaks.toml` when it is given none, so a repository could exclude
//!   itself; it is always given one with `--config`, which comes first in its order of
//!   precedence. Its `.gitleaks.toml` is never read, and neither is a `gitleaks:allow` comment
//!   (`--ignore-gitleaks-allow`).
//! - **No ignore file of the repository counts.** gitleaks reads a `.gitleaksignore` (a list of
//!   fingerprints) in the folder it scans, whatever `--gitleaks-ignore-path` says, and in the
//!   path that option names. So it is given an empty file of Codebase's with that option, and
//!   the git directory as the source to scan, not the work tree: nothing a repository stages,
//!   leaves untracked or commits is in `.git`. `git --staged` reads the index from there as
//!   from the root (verified on 8.30.1 with the ignore file staged, untracked and committed).
//!   No exclusion is left.
//! - **Redaction is always on** (`--redact=100`) and the scanner prints its report on stdout as
//!   JSON, not SARIF, which lacks the file and the line fingerprint. The scanner reaches no
//!   network by itself, and it is not told to.
//! - **A finding holds no value, and no hash of it** (spike 12: a truncated sha256 of a weak
//!   secret falls to a dictionary). The core's reader of gitleaks' JSON does not read the
//!   fields that hold the secret ([`codebase_core::output`]), and what is left here is a rule's
//!   name, a staged file and a line.

use std::collections::BTreeSet;
use std::path::Path;

use codebase_core::adapter::{Adapter, AdapterError, Capability, OutputFormat, RequestError};
use codebase_core::diagnostics::Diagnostic;

/// The intention this crate serves.
pub const INTENTION: &str = "secrets";

/// The provider the first adapter drives.
pub const PROVIDER: &str = "gitleaks";

/// The version of gitleaks the adapter is written for: the one `.pre-commit-config.yaml`
/// pins. What its report looks like in another version is not known.
pub const SCANNER_VERSION: &str = "8.30.1";

/// The adapter of gitleaks, declared as every adapter is, as data. Not the repository's to
/// change: its arguments hold the redaction and the staged scope, and the repository's
/// `.codebase/adapters` cannot name this one.
const ADAPTER: &str = r#"
name = "gitleaks"
provider = "gitleaks"
executable = "gitleaks"

[intentions.secrets]
output = "gitleaks-json"
capabilities = ["check", "position", "rule"]
check = [
  "git",
  "--staged",
  "--redact=100",
  "--ignore-gitleaks-allow",
  "--report-format=json",
  "--report-path=-",
  "--exit-code=1",
  "--log-level=error",
  "--no-banner",
  "--no-color",
]
"#;

/// The configuration Codebase gives the scanner, as the text of the file it writes: the default
/// rules of gitleaks, with no allowlist, no path and no rule of the repository's.
pub const CONFIGURATION: &str = "title = \"Codebase secrets\"\n\n[extend]\nuseDefault = true\n";

/// The name of the empty ignore file written beside the configuration.
pub const IGNORE_FILE: &str = "ignore";

/// The name of the file the configuration is written to.
pub const CONFIGURATION_FILE: &str = "gitleaks.toml";

/// Why the scan cannot be set up.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScanError {
    /// The declared adapter is refused: a defect of this crate.
    #[error("the adapter of {PROVIDER} is not valid: {0}")]
    Adapter(#[from] AdapterError),
    /// The adapter does not declare what the scan needs: a defect of this crate.
    #[error(transparent)]
    Request(#[from] RequestError),
    /// The path of the configuration file is not text, so it cannot be an argument.
    #[error("a path given to the scanner is not valid text")]
    ConfigurationPath,
}

/// The adapter of the scanner.
///
/// # Errors
///
/// [`AdapterError`] if the declaration of this crate is refused by the core, which a test
/// holds off.
pub fn adapter() -> Result<Adapter, AdapterError> {
    Adapter::parse(ADAPTER)
}

/// A scan of the staged files: what to run, and how to read it. The only way to the arguments
/// of the scanner, so that none is built without the redaction, the staged scope and the
/// configuration Codebase gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    executable: String,
    provider: String,
    output: OutputFormat,
    args: Vec<String>,
}

impl Scan {
    /// The scan of the staged files with the configuration written at `configuration`, the
    /// empty ignore file written at `ignore` (both Codebase's, outside the repository), and the
    /// git directory `source` of the repository, absolute, as the folder to scan.
    ///
    /// # Errors
    ///
    /// A [`ScanError`] when a path is not text or when the adapter of this crate is refused.
    pub fn new(configuration: &Path, ignore: &Path, source: &Path) -> Result<Self, ScanError> {
        let adapter = adapter()?;
        let granted = adapter.require(INTENTION, &[Capability::Check])?;
        let mut args = granted.check_args().unwrap_or_default().to_vec();
        args.push("--config".to_owned());
        args.push(text(configuration)?);
        args.push("--gitleaks-ignore-path".to_owned());
        args.push(text(ignore)?);
        // The source is the last argument, the only one that is not an option.
        args.push(text(source)?);
        Ok(Self {
            executable: adapter.executable().to_owned(),
            provider: adapter.provider().to_owned(),
            output: granted.output(),
            args,
        })
    }

    /// The scanner's executable, as the adapter names it.
    #[must_use]
    pub fn executable(&self) -> &str {
        &self.executable
    }

    /// The provider's name, which each finding carries.
    #[must_use]
    pub fn provider(&self) -> &str {
        &self.provider
    }

    /// The dialect of the scanner's report.
    #[must_use]
    pub const fn output(&self) -> OutputFormat {
        self.output
    }

    /// The arguments of the scanner.
    #[must_use]
    pub fn args(&self) -> &[String] {
        &self.args
    }
}

fn text(path: &Path) -> Result<String, ScanError> {
    path.to_str()
        .map(str::to_owned)
        .ok_or(ScanError::ConfigurationPath)
}

/// The report names files that are not staged: it cannot be trusted as the result of this scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mismatch {
    /// How many findings name a file that is not staged, or no file.
    pub findings: usize,
}

impl std::fmt::Display for Mismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let findings = if self.findings == 1 {
            "1 finding".to_owned()
        } else {
            format!("{} findings", self.findings)
        };
        write!(
            f,
            "the scanner reported {findings} on a file that is not staged, so its report cannot \
             be trusted; the file, the rule and the line are not shown"
        )
    }
}

impl std::error::Error for Mismatch {}

/// What a scan found, the findings the core read, kept to the staged files: a finding is on a
/// file of `staged`, once. What the scanner prints is not trusted to name its own files, and a
/// report that names others is refused whole, never read as fewer findings. The order given is
/// kept.
///
/// # Errors
///
/// [`Mismatch`] when a finding names a file that is not in `staged`, or no file.
pub fn normalise(
    findings: Vec<Diagnostic>,
    staged: &[String],
) -> Result<Vec<Diagnostic>, Mismatch> {
    let staged: BTreeSet<&str> = staged.iter().map(String::as_str).collect();
    let outside = findings
        .iter()
        .filter(|finding| {
            !finding
                .location
                .as_ref()
                .is_some_and(|location| staged.contains(location.path.as_str()))
        })
        .count();
    if outside > 0 {
        return Err(Mismatch { findings: outside });
    }
    let mut seen = BTreeSet::new();
    let mut kept = Vec::with_capacity(findings.len());
    for finding in findings {
        let place = finding.location.as_ref().map(|location| {
            (
                location.path.clone(),
                location.region.map(|region| region.start_line),
            )
        });
        if seen.insert((finding.rule.clone(), place)) {
            kept.push(finding);
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests;
