//! The version each provider prints, for the rule map: it is written for versions of a tool, so
//! a result gets central rule names only for a version the map covers.
//!
//! An adapter says how its executable prints the provider's version (`version = ["clippy",
//! "--version"]` for `cargo`). The command runs once per provider that has a finding, under the
//! same limits as the provider. A version that cannot be read (no such declaration, the command
//! cannot be run or fails, it prints no version) is `None`: the result then says the map cannot
//! speak for it, and the lint itself is neither failed nor changed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use codebase_core::config::{Codebase, Limits};

use super::{command_line, start};

/// The version of each of `providers`, by provider name, `None` where it cannot be read.
pub(super) fn read(
    root: &Path,
    codebase: &Codebase,
    providers: &BTreeSet<String>,
    limits: Limits,
) -> BTreeMap<String, Option<String>> {
    providers
        .iter()
        .map(|provider| {
            let version = codebase
                .config()
                .adapters()
                .filter_map(|name| codebase.adapter(name))
                .find(|adapter| adapter.provider() == provider)
                .and_then(|adapter| {
                    let args = adapter.version_args()?;
                    let command = command_line(adapter.executable(), args);
                    let finished = start(root, adapter, args, &command, limits).ok()?;
                    if finished.code != Some(0) {
                        return None;
                    }
                    parse(&String::from_utf8_lossy(&finished.stdout))
                });
            (provider.clone(), version)
        })
        .collect()
}

/// The first word of `text` that is a version: it starts with a digit, holds a dot, and is made
/// of the characters a version is made of. `clippy 0.1.93 (254b59607d 2026-01-19)` gives
/// `0.1.93`; a date has no dot and a hash no dot, so neither is taken for it.
fn parse(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|word| {
        let word = word.strip_prefix('v').unwrap_or(word);
        let end = word
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')))
            .unwrap_or(word.len());
        let version = word.get(..end)?;
        (version.starts_with(|c: char| c.is_ascii_digit()) && version.contains('.'))
            .then(|| version.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn the_version_is_the_first_word_that_looks_like_one() {
        assert_eq!(
            parse("clippy 0.1.93 (254b59607d 2026-01-19)\n").as_deref(),
            Some("0.1.93")
        );
        assert_eq!(
            parse("cargo 1.93.0 (083ac5135 2025-12-15)").as_deref(),
            Some("1.93.0")
        );
        assert_eq!(parse("oxlint v1.97.0\n").as_deref(), Some("1.97.0"));
        assert_eq!(
            parse("Version: 10.16.0-rc.1").as_deref(),
            Some("10.16.0-rc.1")
        );
    }

    #[test]
    fn text_without_a_version_gives_none() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("a tool, built 2026-01-19 (254b59607d)"), None);
        assert_eq!(parse("error: no such command"), None);
    }
}
