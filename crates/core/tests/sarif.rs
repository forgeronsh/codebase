//! The diagnostics family as SARIF 2.1.0: every document validates against the schema, and reads
//! back to the diagnostics it was made from.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

use std::num::NonZeroU32;

use codebase_core::diagnostics::sarif::{from_sarif, to_sarif};
use codebase_core::diagnostics::{Diagnostic, Edit, Fix, Location, Region, Safety, Severity};
use serde_json::Value;

// The SARIF 2.1.0 schema (draft-04), from OASIS, errata 01:
// https://docs.oasis-open.org/sarif/sarif/v2.1.0/errata01/os/schemas/sarif-schema-2.1.0.json
// Downloaded on 2026-12-10, unchanged (sha256 c3b4bb2d6093897483348925aaa73af03b3e3f4bd4ca38cef26dcb4212a2682e).
const SCHEMA: &str = include_str!("fixtures/sarif-schema-2.1.0.json");

fn n(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
}

/// What the vendored schema says is wrong with the document; empty when it is valid SARIF.
fn schema_errors(document: &str) -> Vec<String> {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let validator = jsonschema::draft4::options()
        .should_validate_formats(true)
        .build(&schema)
        .unwrap();
    let instance: Value = serde_json::from_str(document).unwrap();
    validator
        .iter_errors(&instance)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect()
}

/// Panics with every schema error when the document does not validate.
fn assert_valid(document: &str) {
    let errors = schema_errors(document);
    assert!(
        errors.is_empty(),
        "not valid SARIF 2.1.0:\n{}\n{document}",
        errors.join("\n")
    );
}

/// The case of the acceptance: two providers, a finding with a position and a safe fix, one
/// with an unsafe fix, one with no position.
fn two_providers() -> Vec<Diagnostic> {
    let safe = Fix::new(
        Safety::Safe,
        Edit::new("src/app.js", Region::line(n(6)).columns(n(3), n(6)), "let"),
    )
    .described("Use let instead of var.");
    let unsafe_fix = Fix::new(
        Safety::Unsafe,
        Edit::new(
            "src/app.js",
            Region::line(n(7)).columns(n(12), n(14)),
            "===",
        ),
    )
    .with_edit(Edit::new(
        "src/lib.js",
        Region::line(n(1)).columns(n(1), n(1)),
        "\"use strict\";\n",
    ))
    .with_edit(Edit::new(
        "src/app.js",
        Region::line(n(9)).to(n(10), n(2)),
        "",
    ));
    vec![
        Diagnostic::new("oxlint", "no-var", Severity::Error, "Unexpected var.")
            .at(Location::file("src/app.js").region(Region::line(n(6)).columns(n(3), n(6))))
            .with_fix(safe),
        Diagnostic::new(
            "oxlint",
            "eqeqeq",
            Severity::Warning,
            "Expected === and saw ==.",
        )
        .at(Location::file("src/app.js").region(Region::line(n(7)).column(n(12))))
        .with_fix(unsafe_fix),
        Diagnostic::new(
            "osv-scanner",
            "GHSA-xxxx-yyyy-zzzz",
            Severity::Error,
            "A dependency has a known vulnerability.",
        ),
        Diagnostic::new("osv-scanner", "license", Severity::Info, "No licence file.")
            .at(Location::file("package.json")),
    ]
}

#[test]
fn the_diagnostics_of_two_providers_validate_against_the_schema() {
    let document = to_sarif(&two_providers()).unwrap();
    assert_valid(&document);

    let log: Value = serde_json::from_str(&document).unwrap();
    let drivers: Vec<&str> = log["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["tool"]["driver"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(drivers, ["oxlint", "osv-scanner"], "one run per provider");
}

#[test]
fn the_document_reads_back_to_the_same_diagnostics() {
    let diagnostics = two_providers();
    let document = to_sarif(&diagnostics).unwrap();
    assert_eq!(from_sarif(&document).unwrap(), diagnostics);
}

#[test]
fn no_diagnostics_is_a_valid_log_with_no_run() {
    let document = to_sarif(&[]).unwrap();
    assert_valid(&document);
    assert_eq!(from_sarif(&document).unwrap(), []);
}

#[test]
fn paths_that_are_not_uri_references_are_encoded_and_read_back() {
    let diagnostics = vec![
        Diagnostic::new(
            "tool",
            "rule",
            Severity::Warning,
            "Spaces, accents and a colon.",
        )
        .at(Location::file("docs/my file é:1#2%3?.md").region(Region::line(n(1))))
        .with_fix(Fix::new(
            Safety::Safe,
            Edit::new("C:\\temp\\[x].rs", Region::line(n(2)), "text"),
        )),
    ];
    let document = to_sarif(&diagnostics).unwrap();
    assert_valid(&document);
    assert_eq!(from_sarif(&document).unwrap(), diagnostics);
}

#[test]
fn every_combination_of_the_optional_parts_validates_and_reads_back() {
    let locations = [
        None,
        Some(Location::file("a.rs")),
        Some(Location::file("a.rs").region(Region::line(n(3)))),
        Some(Location::file("a.rs").region(Region::line(n(3)).column(n(4)))),
        Some(Location::file("a.rs").region(Region::line(n(3)).columns(n(4), n(9)))),
        Some(Location::file("a.rs").region(Region::line(n(3)).to(n(5), n(1)))),
    ];
    let fixes = [
        None,
        Some(Fix::new(
            Safety::Safe,
            Edit::new("a.rs", Region::line(n(1)), ""),
        )),
        Some(
            Fix::new(Safety::Unsafe, Edit::new("b.rs", Region::line(n(1)), "x"))
                .described("Rewrite it."),
        ),
    ];
    let severities = [Severity::Error, Severity::Warning, Severity::Info];
    let mut diagnostics = Vec::new();
    for location in &locations {
        for fix in &fixes {
            for severity in severities {
                let mut diagnostic = Diagnostic::new("p", "", severity, "");
                if let Some(location) = location {
                    diagnostic = diagnostic.at(location.clone());
                }
                if let Some(fix) = fix {
                    diagnostic = diagnostic.with_fix(fix.clone());
                }
                diagnostics.push(diagnostic);
            }
        }
    }
    let document = to_sarif(&diagnostics).unwrap();
    assert_valid(&document);
    assert_eq!(from_sarif(&document).unwrap(), diagnostics);
}

#[test]
fn diagnostics_come_back_grouped_by_provider_in_order_of_first_appearance() {
    let a1 = Diagnostic::new("a", "r1", Severity::Error, "1");
    let b1 = Diagnostic::new("b", "r2", Severity::Error, "2");
    let a2 = Diagnostic::new("a", "r3", Severity::Error, "3");
    let document = to_sarif(&[a1.clone(), b1.clone(), a2.clone()]).unwrap();
    assert_valid(&document);
    assert_eq!(from_sarif(&document).unwrap(), [a1, a2, b1]);
}

#[test]
fn a_fix_keeps_the_edits_of_a_file_together() {
    let fix = Fix::new(Safety::Safe, Edit::new("a.rs", Region::line(n(1)), "1"))
        .with_edit(Edit::new("b.rs", Region::line(n(1)), "2"))
        .with_edit(Edit::new("a.rs", Region::line(n(2)), "3"));
    let paths: Vec<&str> = fix.edits().iter().map(|edit| edit.path.as_str()).collect();
    assert_eq!(paths, ["a.rs", "a.rs", "b.rs"]);
}

#[test]
fn a_fix_without_a_safety_reads_as_unsafe() {
    let document = r#"{"version":"2.1.0","runs":[{"tool":{"driver":{"name":"t"}},"results":[
        {"ruleId":"r","message":{"text":"m"},"fixes":[{"artifactChanges":[
            {"artifactLocation":{"uri":"a.rs"},"replacements":[{"deletedRegion":{"startLine":1}}]}
        ]}]}
    ]}]}"#;
    assert_valid(document);
    let diagnostics = from_sarif(document).unwrap();
    let safety = diagnostics
        .first()
        .and_then(|diagnostic| diagnostic.fix.as_ref())
        .map(Fix::safety);
    assert_eq!(safety, Some(Safety::Unsafe));
}

#[test]
fn a_document_that_is_not_sarif_is_refused() {
    assert!(from_sarif("{}").is_err());
    assert!(from_sarif(r#"{"version":"2.0.0","runs":[]}"#).is_err());
    assert!(from_sarif("not json").is_err());
}

// `uri-reference` is a format of draft 6 and later: under this draft-04 schema it is not checked,
// so the writer's percent-encoding of paths is tested by reading back, not by the schema.
#[test]
fn the_validation_refuses_what_the_schema_refuses() {
    let log = |result: &str| {
        format!(
            r#"{{"version":"2.1.0","runs":[{{"tool":{{"driver":{{"name":"t"}}}},"results":[{result}]}}]}}"#
        )
    };
    let refused = [
        log(
            r#"{"message":{"text":"m"},"locations":[{"physicalLocation":{"artifactLocation":{"uri":"a.rs"},"region":{"startLine":0}}}]}"#,
        ),
        log(r#"{"message":{"text":"m"},"fixes":[{"artifactChanges":[]}]}"#),
        log(r#"{"message":{"text":"m"},"level":"fatal"}"#),
        log(r#"{"ruleId":"r"}"#),
    ];
    for document in refused {
        assert!(!schema_errors(&document).is_empty(), "accepted: {document}");
    }
}
