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
// so `relative_uri_problem` checks the emitted URIs with the draft 2020-12 format instead.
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

/// Why `uri` does not name a file under the root, or `None` when it does: it must be a valid
/// URI reference (draft 2020-12 `uri-reference`, which draft-04 does not check) with no scheme,
/// no authority, no absolute path and no `.` or `..` segment (`%2E` being the same as `.`), so
/// that it resolves against the root and below it.
fn relative_uri_problem(uri: &str) -> Option<&'static str> {
    let validator = jsonschema::draft202012::options()
        .should_validate_formats(true)
        .build(&serde_json::json!({ "format": "uri-reference" }))
        .unwrap();
    let first_segment = uri.split('/').next().unwrap_or_default();
    if !validator.is_valid(&Value::String(uri.to_owned())) {
        Some("not a URI reference")
    } else if uri.starts_with("//") {
        Some("an authority")
    } else if uri.starts_with('/') {
        Some("an absolute path")
    } else if first_segment.contains(':') {
        Some("a scheme")
    } else if uri
        .to_ascii_lowercase()
        .replace("%2e", ".")
        .split('/')
        .any(|segment| segment == "." || segment == "..")
    {
        Some("a dot segment")
    } else {
        None
    }
}

/// Every `artifactLocation.uri` of a SARIF document, wherever it is.
fn artifact_uris(value: &Value) -> Vec<String> {
    match value {
        Value::Object(fields) => fields
            .iter()
            .flat_map(|(key, field)| match (key.as_str(), field) {
                ("artifactLocation", Value::Object(location)) => location
                    .get("uri")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .into_iter()
                    .collect(),
                _ => artifact_uris(field),
            })
            .collect(),
        Value::Array(items) => items.iter().flat_map(artifact_uris).collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => Vec::new(),
    }
}

/// One diagnostic per path, located in it and fixed in it, so that both kinds of URI are emitted.
fn located_in(paths: &[&str]) -> Vec<Diagnostic> {
    paths
        .iter()
        .map(|path| {
            Diagnostic::new("tool", "rule", Severity::Warning, "m")
                .at(Location::file(*path))
                .with_fix(Fix::new(
                    Safety::Safe,
                    Edit::new(*path, Region::line(n(1)), ""),
                ))
        })
        .collect()
}

#[test]
fn the_uri_check_refuses_what_does_not_name_a_file_under_the_root() {
    for uri in [
        "//host/x",
        "/etc/passwd",
        "file:a.rs",
        "C:/temp",
        "a b",
        "%zz",
        "a#b#c",
        "../x",
        "a/%2E",
        ".",
    ] {
        assert!(relative_uri_problem(uri).is_some(), "accepted: {uri}");
    }
    assert_eq!(relative_uri_problem("src/a%3Ab.rs"), None);
}

#[test]
fn a_path_starting_with_slashes_never_reads_as_an_authority() {
    let paths = ["//host/x", "///x", "/x", "//"];
    let document = to_sarif(&located_in(&paths)).unwrap();
    assert_valid(&document);
    let uris = artifact_uris(&serde_json::from_str(&document).unwrap());
    assert_eq!(uris.len(), paths.len() * 2, "{document}");
    for uri in &uris {
        assert_eq!(relative_uri_problem(uri), None, "{uri}");
    }
    assert_eq!(from_sarif(&document).unwrap(), located_in(&paths));
}

#[test]
fn every_emitted_uri_is_a_relative_reference_for_awkward_paths() {
    let paths = [
        "100%.rs",
        "%2F.rs",
        "a#b.rs",
        "c:d.rs",
        "C:\\temp\\x.rs",
        "my file.rs",
        "\u{e9}\u{e8}/\u{1f600}.rs",
        "q?x=1.rs",
        "[x]@y!$&'()*+,;=.rs",
        "dir/sub/ok.rs",
        "tab\tnewline\n.rs",
    ];
    let document = to_sarif(&located_in(&paths)).unwrap();
    assert_valid(&document);
    let uris = artifact_uris(&serde_json::from_str(&document).unwrap());
    assert_eq!(uris.len(), paths.len() * 2, "{document}");
    for uri in &uris {
        assert_eq!(relative_uri_problem(uri), None, "{uri}");
    }
    assert_eq!(from_sarif(&document).unwrap(), located_in(&paths));
}

/// Paths with a `.` or `..` segment: a reader that resolves their URI against the root may land
/// outside it, or on the root itself, which is no file.
const DOT_PATHS: [&str; 9] = [
    "..",
    ".",
    "../secret.rs",
    "a/../../x.rs",
    "a/..",
    "./a.rs",
    "a/./b.rs",
    "a/.",
    "/../x.rs",
];

#[test]
fn a_path_with_a_dot_segment_is_refused_on_write() {
    for path in DOT_PATHS {
        let located =
            [Diagnostic::new("tool", "rule", Severity::Warning, "m").at(Location::file(path))];
        let fixed = [
            Diagnostic::new("tool", "rule", Severity::Warning, "m").with_fix(Fix::new(
                Safety::Safe,
                Edit::new(path, Region::line(n(1)), ""),
            )),
        ];
        for diagnostics in [&located[..], &fixed[..]] {
            let error = to_sarif(diagnostics).expect_err(path);
            assert!(error.to_string().contains(&format!("{path:?}")), "{error}");
        }
    }
}

#[test]
fn a_uri_with_a_dot_segment_is_refused_on_read() {
    let located = |uri: &str| {
        format!(
            r#"{{"version":"2.1.0","runs":[{{"tool":{{"driver":{{"name":"t"}}}},"results":[{{"message":{{"text":"m"}},"locations":[{{"physicalLocation":{{"artifactLocation":{{"uri":"{uri}"}}}}}}]}}]}}]}}"#
        )
    };
    let fixed = |uri: &str| {
        format!(
            r#"{{"version":"2.1.0","runs":[{{"tool":{{"driver":{{"name":"t"}}}},"results":[{{"message":{{"text":"m"}},"fixes":[{{"artifactChanges":[{{"artifactLocation":{{"uri":"{uri}"}},"replacements":[{{"deletedRegion":{{"startLine":1}}}}]}}]}}]}}]}}]}}"#
        )
    };
    // RFC 3986 makes `%2E` the same as `.`, so the encoded forms name the same segments.
    for uri in ["../x.rs", "a/./b.rs", "%2E%2E/x.rs", "a/%2e", ".%2E/x.rs"] {
        for document in [located(uri), fixed(uri)] {
            assert_valid(&document);
            assert!(from_sarif(&document).is_err(), "accepted: {document}");
        }
    }
}

#[test]
fn dots_inside_a_segment_name_are_kept() {
    let paths = ["...", "..a", "a..", ".hidden/x.rs", "a/.b/c..d/.../x.rs"];
    let document = to_sarif(&located_in(&paths)).unwrap();
    assert_valid(&document);
    for uri in artifact_uris(&serde_json::from_str(&document).unwrap()) {
        assert_eq!(relative_uri_problem(&uri), None, "{uri}");
    }
    assert_eq!(from_sarif(&document).unwrap(), located_in(&paths));
}

// Valid SARIF 2.1.0 that other tools emit, as opposed to the core's own: each document is first
// checked against the schema, so that the test cannot read something the schema refuses.

/// Reads a document the schema accepts.
fn read_valid(document: &Value) -> Vec<Diagnostic> {
    let text = document.to_string();
    assert_valid(&text);
    from_sarif(&text).unwrap()
}

/// A log of one run of the tool `tool` with these `results`.
fn log(driver: Value, results: Value) -> Value {
    serde_json::json!({
        "version": "2.1.0",
        "runs": [{ "tool": { "driver": driver }, "results": results }],
    })
}

fn located(uri: &str, region: Value) -> Value {
    serde_json::json!([{
        "physicalLocation": { "artifactLocation": { "uri": uri }, "region": region }
    }])
}

#[test]
fn runs_and_results_may_be_null() {
    let none = serde_json::json!({ "version": "2.1.0", "runs": null });
    assert!(read_valid(&none).is_empty());
    // `results` is null in the log of a tool that failed to start (3.14.23); the schema says
    // array only, so this one is not checked against it.
    let run = serde_json::json!({
        "version": "2.1.0",
        "runs": [{ "tool": { "driver": { "name": "t" } }, "results": null }],
    });
    assert!(from_sarif(&run.to_string()).unwrap().is_empty());
}

#[test]
fn a_message_given_by_id_is_looked_up_in_the_rule_then_in_the_global_strings() {
    let driver = serde_json::json!({
        "name": "t",
        "globalMessageStrings": {
            "shared": { "text": "Global {0}." },
            "both": { "text": "from the globals" },
        },
        "rules": [{
            "id": "r1",
            "messageStrings": { "own": { "text": "Unused \"{0}\" at line {1}; {{braces}}." }, "both": { "text": "from the rule" } },
        }],
    });
    let results = serde_json::json!([
        { "ruleId": "r1", "message": { "id": "own", "arguments": ["x", "7"] } },
        { "ruleId": "r1", "message": { "id": "shared", "arguments": ["y"] } },
        { "ruleId": "r1", "message": { "id": "both" } },
    ]);
    let read = read_valid(&log(driver, results));
    let messages: Vec<&str> = read.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "Unused \"x\" at line 7; {braces}.",
            "Global y.",
            "from the rule"
        ]
    );
}

#[test]
fn a_message_id_nobody_defines_is_still_refused() {
    let results = serde_json::json!([{ "ruleId": "r", "message": { "id": "missing" } }]);
    let text = log(serde_json::json!({ "name": "t" }), results).to_string();
    assert_valid(&text);
    assert!(from_sarif(&text).is_err());
}

#[test]
fn a_text_message_fills_its_placeholders_and_braces_round_trip() {
    let results = serde_json::json!([
        { "ruleId": "r", "message": { "text": "Variable '{0}' is uninitialized.", "arguments": ["pBuffer"] } },
    ]);
    let read = read_valid(&log(serde_json::json!({ "name": "t" }), results));
    assert_eq!(read[0].message, "Variable 'pBuffer' is uninitialized.");
    // What the core writes, it reads back, whatever braces the message has.
    let diagnostics = vec![
        Diagnostic::new(
            "t",
            "r",
            Severity::Error,
            "expected `{` or `}`, not {0} or {{",
        )
        .at(Location::file("a.rs").region(Region::line(n(1)))),
    ];
    let written = to_sarif(&diagnostics).unwrap();
    assert_valid(&written);
    assert_eq!(from_sarif(&written).unwrap(), diagnostics);
}

#[test]
fn a_region_given_by_offsets_alone_keeps_the_file_without_a_region() {
    let region = serde_json::json!({ "charOffset": 10, "charLength": 3 });
    let results = serde_json::json!([
        { "ruleId": "r", "message": { "text": "m" }, "locations": located("src/a.rs", region) },
    ]);
    let read = read_valid(&log(serde_json::json!({ "name": "t" }), results));
    assert_eq!(read[0].location, Some(Location::file("src/a.rs")));
    let region = serde_json::json!({ "byteOffset": 4, "byteLength": 1 });
    let results = serde_json::json!([
        { "ruleId": "r", "message": { "text": "m" }, "locations": located("src/a.rs", region) },
    ]);
    let read = read_valid(&log(serde_json::json!({ "name": "t" }), results));
    assert_eq!(read[0].location, Some(Location::file("src/a.rs")));
}

#[test]
fn a_physical_location_without_an_artifact_location_is_a_finding_without_a_file() {
    let results = serde_json::json!([{
        "ruleId": "r",
        "message": { "text": "m" },
        "locations": [{ "physicalLocation": { "address": { "absoluteAddress": 4096 } } }],
    }]);
    let read = read_valid(&log(serde_json::json!({ "name": "t" }), results));
    assert_eq!(read[0].location, None);
}

#[test]
fn an_artifact_location_given_by_index_is_the_uri_of_that_artifact() {
    let document = serde_json::json!({
        "version": "2.1.0",
        "runs": [{
            "tool": { "driver": { "name": "t" } },
            "artifacts": [{ "location": { "uri": "src/one.rs" } }, { "location": { "uri": "src/two%20x.rs" } }],
            "results": [{
                "ruleId": "r",
                "message": { "text": "m" },
                "locations": [{ "physicalLocation": {
                    "artifactLocation": { "index": 1 },
                    "region": { "startLine": 3 },
                } }],
            }],
        }],
    });
    let read = read_valid(&document);
    assert_eq!(
        read[0].location,
        Some(Location::file("src/two x.rs").region(Region::line(n(3))))
    );
}

#[test]
fn a_rule_named_by_rule_id_or_by_index_gives_its_id() {
    let driver = serde_json::json!({
        "name": "t",
        "rules": [{ "id": "first" }, { "id": "second" }],
    });
    let results = serde_json::json!([
        { "rule": { "id": "first" }, "message": { "text": "m" } },
        { "ruleIndex": 1, "message": { "text": "m" } },
        { "rule": { "index": 0 }, "message": { "text": "m" } },
    ]);
    let read = read_valid(&log(driver, results));
    let rules: Vec<&str> = read.iter().map(|d| d.rule.as_str()).collect();
    assert_eq!(rules, ["first", "second", "first"]);
}

#[test]
fn a_result_without_a_level_takes_it_from_its_kind_then_its_rule() {
    let driver = serde_json::json!({
        "name": "t",
        "rules": [
            { "id": "strict", "defaultConfiguration": { "level": "error" } },
            { "id": "plain" },
            { "id": "overridden", "defaultConfiguration": { "level": "error" } },
        ],
    });
    let document = serde_json::json!({
        "version": "2.1.0",
        "runs": [{
            "tool": { "driver": driver },
            "invocations": [{
                "executionSuccessful": true,
                "ruleConfigurationOverrides": [
                    { "descriptor": { "index": 2 }, "configuration": { "level": "note" } },
                ],
            }],
            "results": [
                { "ruleId": "strict", "message": { "text": "m" } },
                { "ruleId": "plain", "message": { "text": "m" } },
                { "message": { "text": "m" } },
                { "ruleId": "plain", "kind": "pass", "message": { "text": "m" } },
                { "ruleId": "plain", "kind": "fail", "message": { "text": "m" } },
                { "ruleId": "strict", "kind": "review", "message": { "text": "m" } },
                { "ruleId": "overridden", "ruleIndex": 2, "provenance": { "invocationIndex": 0 }, "message": { "text": "m" } },
            ],
        }],
    });
    let read = read_valid(&document);
    let severities: Vec<Severity> = read.iter().map(|d| d.severity).collect();
    assert_eq!(
        severities,
        [
            Severity::Error,
            Severity::Warning,
            Severity::Warning,
            Severity::Info,
            Severity::Warning,
            Severity::Info,
            Severity::Info,
        ]
    );
}

#[test]
fn a_fix_region_given_by_offsets_alone_is_refused() {
    let results = serde_json::json!([{
        "ruleId": "r",
        "message": { "text": "m" },
        "fixes": [{ "artifactChanges": [{
            "artifactLocation": { "uri": "a.rs" },
            "replacements": [{ "deletedRegion": { "charOffset": 1, "charLength": 2 } }],
        }] }],
    }]);
    let text = log(serde_json::json!({ "name": "t" }), results).to_string();
    assert_valid(&text);
    assert!(from_sarif(&text).is_err());
}
