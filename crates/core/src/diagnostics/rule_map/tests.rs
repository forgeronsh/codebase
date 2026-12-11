use std::collections::BTreeMap;

use super::{Coverage, RuleMap, ToolRules};
use crate::diagnostics::report::{Report, not_covered};
use crate::diagnostics::{Diagnostic, Severity};

/// Biome names the unused import and the unused parameter apart, ESLint names both
/// `no-unused-vars`: one central rule, several native ones.
const BIOME: ToolRules = ToolRules {
    provider: "biome",
    versions: &["2.6.10"],
    rules: &[
        ("correctness/noUnusedVariables", "no-unused-vars"),
        ("correctness/noUnusedFunctionParameters", "no-unused-vars"),
        ("suspicious/noDebugger", "no-debugger"),
    ],
};

const MAP: RuleMap = RuleMap::new(&[BIOME]);

fn finding(provider: &str, rule: &str) -> Diagnostic {
    Diagnostic::new(provider, rule, Severity::Error, "message")
}

fn versions(provider: &str, version: Option<&str>) -> BTreeMap<String, Option<String>> {
    BTreeMap::from([(provider.to_owned(), version.map(str::to_owned))])
}

fn central(report: &Report) -> Vec<Option<&str>> {
    report.diagnostics.iter().map(Diagnostic::central).collect()
}

#[test]
fn two_native_rules_mapped_to_one_central_rule_give_the_same_central_name() {
    let report = Report::new(
        "0",
        vec![
            finding("biome", "correctness/noUnusedVariables"),
            finding("biome", "correctness/noUnusedFunctionParameters"),
            finding("biome", "suspicious/noDebugger"),
        ],
    )
    .central_rules(&MAP, &versions("biome", Some("2.6.10")));
    assert_eq!(
        central(&report),
        [
            Some("no-unused-vars"),
            Some("no-unused-vars"),
            Some("no-debugger")
        ]
    );
    assert!(report.rule_map.not_covered.is_empty());
    assert!(report.rule_map.unknown_rules.is_empty());
}

#[test]
fn a_native_rule_the_map_does_not_know_has_no_central_name_and_is_listed_once() {
    let report = Report::new(
        "0",
        vec![
            finding("biome", "style/useConst"),
            finding("biome", "style/useConst"),
            finding("biome", "correctness/noUnusedVariables"),
        ],
    )
    .central_rules(&MAP, &versions("biome", Some("2.6.10")));
    assert_eq!(central(&report), [None, None, Some("no-unused-vars")]);
    assert_eq!(report.rule_map.unknown_rules.len(), 1);
    assert_eq!(report.rule_map.unknown_rules[0].rule, "style/useConst");
}

#[test]
fn a_version_the_map_was_not_written_for_gives_no_central_name_and_says_so() {
    let report = Report::new("0", vec![finding("biome", "correctness/noUnusedVariables")])
        .central_rules(&MAP, &versions("biome", Some("2.7.0")));
    assert_eq!(central(&report), [None]);
    let [gap] = report.rule_map.not_covered.as_slice() else {
        panic!("{:?}", report.rule_map);
    };
    assert_eq!(gap.reason, not_covered::VERSION_NOT_COVERED);
    assert_eq!(gap.tool_version.as_deref(), Some("2.7.0"));
    // The rule is known to the map, but the map does not speak for this version: it is not an
    // unknown rule.
    assert!(report.rule_map.unknown_rules.is_empty());
}

#[test]
fn an_unknown_version_and_a_tool_the_map_lacks_are_told_apart() {
    let unknown = Report::new("0", vec![finding("biome", "suspicious/noDebugger")])
        .central_rules(&MAP, &BTreeMap::new());
    assert_eq!(
        unknown.rule_map.not_covered[0].reason,
        not_covered::VERSION_UNKNOWN
    );
    assert_eq!(unknown.rule_map.not_covered[0].tool_version, None);
    let lacking = Report::new("0", vec![finding("oxlint", "eslint(no-debugger)")])
        .central_rules(&MAP, &versions("oxlint", Some("1.97.0")));
    assert_eq!(
        lacking.rule_map.not_covered[0].reason,
        not_covered::TOOL_NOT_IN_MAP
    );
    assert_eq!(central(&lacking), [None]);
}

#[test]
fn a_provider_that_names_a_central_rule_as_its_own_gets_no_central_name() {
    // The invariant: a name from a provider is its native rule, and the central name comes from
    // the map only. A native rule spelled like a central one is looked up as a native rule.
    let report = Report::new("0", vec![finding("biome", "no-unused-vars")])
        .central_rules(&MAP, &versions("biome", Some("2.6.10")));
    assert_eq!(central(&report), [None]);
    assert_eq!(report.rule_map.unknown_rules[0].rule, "no-unused-vars");
}

#[test]
fn applying_the_map_twice_gives_the_same_result() {
    let versions = versions("biome", Some("2.6.10"));
    let once = Report::new(
        "0",
        vec![
            finding("biome", "style/useConst"),
            finding("biome", "suspicious/noDebugger"),
        ],
    )
    .central_rules(&MAP, &versions);
    let twice = once.clone().central_rules(&MAP, &versions);
    assert_eq!(once, twice);
}

#[test]
fn coverage_tells_the_four_cases() {
    assert!(matches!(
        MAP.coverage("biome", Some("2.6.10")),
        Coverage::Covered(_)
    ));
    assert_eq!(
        MAP.coverage("biome", Some("2.6.11")),
        Coverage::VersionNotCovered
    );
    assert_eq!(MAP.coverage("biome", None), Coverage::VersionUnknown);
    assert_eq!(
        MAP.coverage("eslint", Some("10.16.0")),
        Coverage::ToolNotInMap
    );
}

#[test]
fn the_shipped_map_covers_clippy_unused_variables() {
    let report = Report::new(
        "0",
        vec![
            finding("clippy", "unused_variables"),
            finding("clippy", "clippy::ptr_arg"),
        ],
    )
    .central_rules(&RuleMap::shipped(), &versions("clippy", Some("0.1.93")));
    assert_eq!(central(&report), [Some("no-unused-vars"), None]);
}
