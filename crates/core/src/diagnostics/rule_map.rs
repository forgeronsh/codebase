//! The rule map: which native rule of a tool is which central rule (decision of the owner,
//! 2026-12-11, CB-86).
//!
//! Tools name one defect differently, and one central rule can be several native rules (Biome's
//! `noUnusedVariables` and `noUnusedFunctionParameters` are both ESLint's `no-unused-vars`). A
//! central rule is the equivalence class of the native rules that report the same defect, so
//! that what later folds rules together (baselines, waivers) keys on the class, never on a
//! tool's own id.
//!
//! The map is shipped with Codebase ([`RuleMap::shipped`]), never read from a repository, and it
//! is written for a version of each tool: a rule means what it meant when the entry was
//! checked. A run with a version the map was not written for gets no central name, and the
//! result says so ([`Report::central_rules`]). The central name of a finding comes only from
//! here: [`Diagnostic`] has no way to set it from outside this module family, so a provider's
//! output, a hook's answer or a SARIF log can never claim one.

use std::collections::{BTreeMap, BTreeSet};

use super::Diagnostic;
use super::report::{NotCovered, Report, UnknownRule, not_covered};

/// The rules of one tool, as they were checked for some versions of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolRules {
    /// The provider, as an adapter names it and a finding carries it (`clippy`).
    pub provider: &'static str,
    /// The versions of the tool the entries were checked against, as the tool prints them
    /// (`0.1.93`).
    pub versions: &'static [&'static str],
    /// Native rule to central rule.
    pub rules: &'static [(&'static str, &'static str)],
}

/// clippy, as it ships with Rust 1.93.0 (`cargo clippy --version`: `clippy 0.1.93`, checked on
/// 2026-12-11 on the fixture of CB-84). A native rule joins the map when it is checked to mean
/// the central rule; the others of the fixture (`clippy::bool_comparison`, `clippy::ptr_arg`)
/// have no central rule yet, and `clippy::dbg_macro` is only an approximation of `no-debugger`
/// (spike 01, rule-map.md), which is not an equivalence.
pub const CLIPPY: ToolRules = ToolRules {
    provider: "clippy",
    versions: &["0.1.93"],
    rules: &[("unused_variables", "no-unused-vars")],
};

/// A set of [`ToolRules`].
#[derive(Clone, Copy, Debug)]
pub struct RuleMap {
    tools: &'static [ToolRules],
}

/// What the map holds for a provider run at some version.
#[derive(Debug, PartialEq, Eq)]
pub enum Coverage<'a> {
    /// The map was written for this tool and this version.
    Covered(&'a ToolRules),
    /// The map holds no rule of this tool at all.
    ToolNotInMap,
    /// The tool is in the map, but not at this version.
    VersionNotCovered,
    /// The version of the tool is not known, so nothing can be said of it.
    VersionUnknown,
}

impl RuleMap {
    /// A map of these tools.
    #[must_use]
    pub const fn new(tools: &'static [ToolRules]) -> Self {
        Self { tools }
    }

    /// The map that ships with Codebase.
    #[must_use]
    pub const fn shipped() -> Self {
        Self::new(&[CLIPPY])
    }

    /// What the map holds for `provider` run at `version`, `None` when the version is not known.
    #[must_use]
    pub fn coverage(&self, provider: &str, version: Option<&str>) -> Coverage<'_> {
        let Some(tool) = self.tools.iter().find(|tool| tool.provider == provider) else {
            return Coverage::ToolNotInMap;
        };
        match version {
            None => Coverage::VersionUnknown,
            Some(version) if tool.versions.contains(&version) => Coverage::Covered(tool),
            Some(_) => Coverage::VersionNotCovered,
        }
    }
}

impl ToolRules {
    /// The central rule of a native rule, if the entry has it.
    #[must_use]
    pub fn central(&self, native: &str) -> Option<&'static str> {
        self.rules
            .iter()
            .find(|(rule, _)| *rule == native)
            .map(|(_, central)| *central)
    }
}

impl Report {
    /// The same result, with the central rule of each finding from `map` and what the map did
    /// not cover, said. `versions` is the version each provider printed, by provider name; a
    /// provider with no entry, or with `None`, has an unknown version.
    ///
    /// Only the providers that have a finding are looked at. Whatever central rule a finding
    /// held is dropped first: the names come from the map and from nowhere else, so applying the
    /// map again to findings a hook rewrote gives the same result.
    #[must_use]
    pub fn central_rules(
        mut self,
        map: &RuleMap,
        versions: &BTreeMap<String, Option<String>>,
    ) -> Self {
        let providers: BTreeSet<String> = self
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.provider.clone())
            .collect();
        self.rule_map = Default::default();
        for diagnostic in &mut self.diagnostics {
            diagnostic.central = None;
        }
        let mut unknown = BTreeSet::new();
        for provider in providers {
            let version = versions.get(&provider).and_then(Option::as_deref);
            let reason = match map.coverage(&provider, version) {
                Coverage::Covered(tool) => {
                    for diagnostic in self
                        .diagnostics
                        .iter_mut()
                        .filter(|diagnostic| diagnostic.provider == provider)
                    {
                        match tool.central(&diagnostic.rule) {
                            Some(central) => diagnostic.central = Some(central.to_owned()),
                            None => {
                                unknown.insert((provider.clone(), diagnostic.rule.clone()));
                            }
                        }
                    }
                    continue;
                }
                Coverage::ToolNotInMap => not_covered::TOOL_NOT_IN_MAP,
                Coverage::VersionNotCovered => not_covered::VERSION_NOT_COVERED,
                Coverage::VersionUnknown => not_covered::VERSION_UNKNOWN,
            };
            self.rule_map.not_covered.push(NotCovered {
                provider,
                tool_version: version.map(str::to_owned),
                reason,
            });
        }
        self.rule_map.unknown_rules = unknown
            .into_iter()
            .map(|(provider, rule)| UnknownRule { provider, rule })
            .collect();
        self
    }
}

impl Diagnostic {
    /// The central rule of the finding's equivalence class, from the rule map only: `None` when
    /// the map was not applied, does not cover the tool at this version, or does not know the
    /// native rule ([`Report::central_rules`] says which).
    #[must_use]
    pub fn central(&self) -> Option<&str> {
        self.central.as_deref()
    }
}

#[cfg(test)]
mod tests;
