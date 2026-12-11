//! A result as a SARIF 2.1.0 log (`report_to_sarif`): the findings of its JSON document, the
//! central rule beside the native one, and a run that says when a provider gave no result.

use codebase_core::diagnostics::json::to_json;
use codebase_core::diagnostics::sarif::{from_sarif, report_to_sarif};
use serde_json::Value;

use super::fixture::{fixture, fixture_with_central_rules, fixture_with_failed};

// The SARIF 2.1.0 schema (draft-04), the vendored copy of tests/sarif.rs.
const SCHEMA: &str = include_str!("../fixtures/sarif-schema-2.1.0.json");

/// The log, parsed, after it validated against the vendored schema.
fn valid(document: &str) -> Value {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let validator = jsonschema::draft4::options()
        .should_validate_formats(true)
        .build(&schema)
        .unwrap();
    let log: Value = serde_json::from_str(document).unwrap();
    let errors: Vec<String> = validator
        .iter_errors(&log)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect();
    assert!(errors.is_empty(), "not SARIF 2.1.0: {errors:?}\n{document}");
    log
}

fn results(log: &Value) -> Vec<&Value> {
    log["runs"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|run| run["results"].as_array().unwrap())
        .collect()
}

#[test]
fn the_log_of_a_result_validates_and_holds_the_findings_of_its_json_document() {
    let report = fixture_with_central_rules();
    let log = valid(&report_to_sarif(&report).unwrap());
    let json: Value = serde_json::from_str(&to_json(&report).unwrap()).unwrap();
    let mut from_json: Vec<(String, String)> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["provider"].as_str().unwrap().to_owned(),
                d["rule"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let mut from_sarif: Vec<(String, String)> = log["runs"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|run| {
            let provider = run["tool"]["driver"]["name"].as_str().unwrap().to_owned();
            run["results"]
                .as_array()
                .unwrap()
                .iter()
                .map(move |r| (provider.clone(), r["ruleId"].as_str().unwrap().to_owned()))
        })
        .collect();
    from_json.sort();
    from_sarif.sort();
    assert_eq!(from_sarif, from_json);
}

#[test]
fn the_central_rule_is_a_property_of_the_result_beside_the_native_rule_id() {
    let log = valid(&report_to_sarif(&fixture_with_central_rules()).unwrap());
    let with: Vec<_> = results(&log)
        .into_iter()
        .filter_map(|r| {
            r["properties"]["centralRule"]
                .as_str()
                .map(|central| (r["ruleId"].as_str().unwrap().to_owned(), central.to_owned()))
        })
        .collect();
    assert_eq!(
        with,
        [("noUnusedVariables".to_owned(), "no-unused-vars".to_owned())]
    );
}

#[test]
fn a_result_the_map_did_not_cover_has_no_central_rule() {
    let log = valid(&report_to_sarif(&fixture()).unwrap());
    assert!(
        results(&log)
            .iter()
            .all(|result| result.get("properties").is_none())
    );
}

#[test]
fn reading_a_log_back_never_gives_a_finding_a_central_rule() {
    let document = report_to_sarif(&fixture_with_central_rules()).unwrap();
    assert!(document.contains("centralRule"));
    let read = from_sarif(&document).unwrap();
    assert!(!read.is_empty());
    assert!(read.iter().all(|diagnostic| diagnostic.central().is_none()));
}

#[test]
fn a_provider_that_gave_no_result_is_a_run_that_did_not_succeed() {
    let report = fixture_with_failed();
    let log = valid(&report_to_sarif(&report).unwrap());
    let failed: Vec<(&str, &Value)> = log["runs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|run| run["invocations"][0]["executionSuccessful"] == false)
        .map(|run| {
            (
                run["tool"]["driver"]["name"].as_str().unwrap(),
                &run["invocations"][0]["toolExecutionNotifications"][0]["message"]["text"],
            )
        })
        .collect();
    let names: Vec<&str> = failed.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["json-lint", "ts-files"]);
    assert!(failed[0].1.as_str().unwrap().contains("jsonlint"));
    // The runs that gave findings say they succeeded.
    assert!(
        log["runs"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|run| !run["results"].as_array().unwrap().is_empty())
            .all(|run| run["invocations"][0]["executionSuccessful"] == true)
    );
}

#[test]
fn a_clean_result_is_a_log_with_no_run() {
    let mut report = fixture();
    report.diagnostics.clear();
    let log = valid(&report_to_sarif(&report).unwrap());
    assert_eq!(log["runs"].as_array().unwrap().len(), 0);
}
