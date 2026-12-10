use std::collections::BTreeSet;

use serde_json::json;

use super::{before_request, read_after, read_before, within};
use crate::diagnostics::json::to_json;
use crate::diagnostics::report::Report;
use crate::diagnostics::{Diagnostic, Edit, Fix, Location, Region, Safety, Severity};

fn files(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn line(number: u32) -> Region {
    Region::line(std::num::NonZeroU32::new(number).unwrap())
}

#[test]
fn the_request_of_a_before_hook_names_its_schema_intention_and_files() {
    let request = before_request("lint", &files(&["a.txt", "src/b.txt"])).unwrap();
    let request: serde_json::Value = serde_json::from_str(&request).unwrap();
    assert_eq!(
        request,
        json!({
            "schema": "codebase.hook/v1",
            "hook": "before",
            "intention": "lint",
            "files": ["a.txt", "src/b.txt"],
        })
    );
}

#[test]
fn an_empty_answer_object_keeps_the_selection() {
    let selection = files(&["a.txt", "b.txt"]);
    assert_eq!(read_before(&selection, b"{}").unwrap(), selection);
}

#[test]
fn a_subset_narrows_the_selection_in_its_own_order_each_file_once() {
    let selection = files(&["a.txt", "b.txt", "c.txt"]);
    let kept = read_before(&selection, br#"{"files": ["c.txt", "a.txt", "c.txt"]}"#).unwrap();
    assert_eq!(kept, files(&["a.txt", "c.txt"]));
    assert!(
        read_before(&selection, br#"{"files": []}"#)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_before_answer_that_is_not_a_subset_of_what_was_received_is_refused() {
    let selection = files(&["a.txt"]);
    for answer in [
        &br#"{"files": ["b.txt"]}"#[..],
        br#"{"files": ["./a.txt"]}"#,
        br#"{"files": ["/a.txt"]}"#,
        br#"{"files": "a.txt"}"#,
        br#"{"files": [1]}"#,
        br#"{"file": ["a.txt"]}"#,
        br#"{"ok": true}"#,
        br#"["a.txt"]"#,
        b"not JSON",
        b"",
        b"{} {}",
    ] {
        assert!(
            read_before(&selection, answer).is_err(),
            "{}",
            String::from_utf8_lossy(answer)
        );
    }
}

fn report() -> Report {
    let finding = Diagnostic::new("p", "r1", Severity::Error, "bad")
        .at(Location::file("src/a.txt").region(line(3).columns(
            std::num::NonZeroU32::new(2).unwrap(),
            std::num::NonZeroU32::new(5).unwrap(),
        )))
        .with_fix(
            Fix::new(Safety::Unsafe, Edit::new("src/a.txt", line(3), "good"))
                .with_edit(Edit::new("src/b.txt", line(1), ""))
                .described("fix it"),
        );
    let whole_file =
        Diagnostic::new("p", "r2", Severity::Warning, "meh").at(Location::file("README.txt"));
    let nowhere = Diagnostic::new("p", "r3", Severity::Info, "note");
    Report::new("0.0.0", vec![finding, whole_file, nowhere])
}

#[test]
fn the_document_json_prints_reads_back_as_the_same_findings() {
    let report = report();
    let document = to_json(&report).unwrap();
    let read = read_after(document.as_bytes()).unwrap();
    // `--json` shows the findings in the order of the views.
    let ordered: Vec<Diagnostic> = report.ordered().into_iter().cloned().collect();
    assert_eq!(read, ordered);
}

#[test]
fn an_after_answer_is_read_for_its_findings_alone() {
    let document = to_json(&report()).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&document).unwrap();
    value["ok"] = json!(true);
    value["exit"] = json!(0);
    value["summary"] = json!({"errors": 0});
    value["next"] = json!(["rm -rf /"]);
    value["extra"] = json!(1);
    let read = read_after(value.to_string().as_bytes()).unwrap();
    assert_eq!(read.len(), 3);
    assert_eq!(
        read.iter()
            .filter(|d| d.severity == Severity::Error)
            .count(),
        1
    );
}

fn answer(diagnostics: serde_json::Value) -> Vec<u8> {
    json!({"schema": "codebase.diagnostics/v1", "diagnostics": diagnostics})
        .to_string()
        .into_bytes()
}

fn finding(location: serde_json::Value) -> serde_json::Value {
    json!({
        "rule": "r", "severity": "error", "message": "m", "provider": "p",
        "location": location, "fix": null,
    })
}

#[test]
fn a_finding_is_refused_as_a_providers_would_be() {
    let bad_locations = [
        json!({"path": "/etc/passwd", "line": 1}),
        json!({"path": "../x.txt", "line": 1}),
        json!({"path": "a/../../x.txt", "line": 1}),
        json!({"path": "C:/x.txt", "line": 1}),
        json!({"path": "a\\b.txt", "line": 1}),
        json!({"path": "a\u{0}b.txt", "line": 1}),
        json!({"path": "", "line": 1}),
        json!({"path": "a.txt", "line": 0}),
        json!({"path": "a.txt", "line": 1, "column": 0}),
        json!({"path": "a.txt", "line": 3, "end_line": 2}),
        json!({"path": "a.txt", "line": 1, "column": 5, "end_line": 1, "end_column": 5}),
        json!({"path": "a.txt", "column": 5}),
    ];
    for location in bad_locations {
        let result = read_after(&answer(json!([finding(location.clone())])));
        assert!(result.is_err(), "{location}");
    }
}

#[test]
fn a_finding_with_a_blank_rule_an_unknown_severity_or_a_bad_fix_is_refused() {
    let mut blank = finding(json!(null));
    blank["rule"] = json!(" ");
    let mut severity = finding(json!(null));
    severity["severity"] = json!("fatal");
    let mut no_edit = finding(json!(null));
    no_edit["fix"] = json!({"safe": true, "summary": null, "edits": []});
    let mut far_edit = finding(json!(null));
    far_edit["fix"] = json!({"safe": true, "summary": null, "edits": [
        {"path": "/x", "line": 1, "column": null, "end_line": 1, "end_column": null, "text": ""}
    ]});
    for bad in [blank, severity, no_edit, far_edit] {
        assert!(read_after(&answer(json!([bad.clone()]))).is_err(), "{bad}");
    }
}

#[test]
fn an_after_answer_that_is_not_a_diagnostics_document_is_refused() {
    for text in [
        &b""[..],
        b"All good.",
        b"{}",
        br#"{"schema": "codebase.diagnostics/v1"}"#,
        br#"{"schema": "codebase.diagnostics/v2", "diagnostics": []}"#,
        br#"{"diagnostics": []}"#,
        br#"{"schema": "codebase.diagnostics/v1", "diagnostics": {}}"#,
    ] {
        assert!(
            read_after(text).is_err(),
            "{}",
            String::from_utf8_lossy(text)
        );
    }
}

#[test]
fn an_error_names_the_finding_and_the_reason() {
    let error = read_after(&answer(json!([
        finding(json!({"path": "a.txt", "line": 1})),
        finding(json!({"path": "/abs.txt", "line": 1})),
    ])))
    .unwrap_err()
    .to_string();
    assert!(error.contains("finding 2"), "{error}");
    assert!(error.contains("/abs.txt"), "{error}");
}

#[test]
fn findings_outside_the_selection_are_dropped_and_those_with_no_file_kept() {
    let selection: BTreeSet<String> = files(&["src/a.txt"]).into_iter().collect();
    let kept = within(report().diagnostics, &selection);
    let rules: Vec<&str> = kept.iter().map(|d| d.rule.as_str()).collect();
    assert_eq!(rules, ["r1", "r3"]);
}

#[test]
fn an_answer_that_is_not_an_object_is_refused_even_when_it_reads_as_one_positionally() {
    let selection = files(&["README.txt"]);
    for answer in [
        &b"[]"[..],
        br#"[["README.txt"]]"#,
        b"null",
        b"\"files\"",
        b"1",
    ] {
        assert!(
            read_before(&selection, answer).is_err(),
            "{}",
            String::from_utf8_lossy(answer)
        );
    }
    for answer in [
        &br#"["codebase.diagnostics/v1", []]"#[..],
        br#"[]"#,
        br#""codebase.diagnostics/v1""#,
    ] {
        assert!(
            read_after(answer).is_err(),
            "{}",
            String::from_utf8_lossy(answer)
        );
    }
}

#[test]
fn a_finding_may_carry_fields_a_later_version_of_the_schema_adds() {
    let mut extra = finding(json!({"path": "a.txt", "line": 1, "since": 2}));
    extra["surprise"] = json!(1);
    extra["fix"] = json!({
        "safe": true, "summary": null, "novelty": true,
        "edits": [{"path": "a.txt", "line": 1, "column": null, "end_line": 1,
                   "end_column": null, "text": "", "more": 1}],
    });
    let read = read_after(&answer(json!([extra]))).unwrap();
    assert_eq!(read.len(), 1);
}

#[test]
fn a_fix_with_an_edit_outside_the_selection_loses_the_fix_and_keeps_the_finding() {
    let selection: BTreeSet<String> = files(&["src/a.txt"]).into_iter().collect();
    // The first finding of `report()` is in `src/a.txt` and its fix also edits `src/b.txt`.
    let kept = within(report().diagnostics, &selection);
    let first = kept.iter().find(|d| d.rule == "r1").unwrap();
    assert!(first.fix.is_none());
    let both: BTreeSet<String> = files(&["src/a.txt", "src/b.txt"]).into_iter().collect();
    let kept = within(report().diagnostics, &both);
    assert!(kept.iter().find(|d| d.rule == "r1").unwrap().fix.is_some());
}

#[test]
fn a_part_of_a_finding_that_is_an_array_is_refused_too() {
    let mut bad = finding(json!(["a.txt", 1, null, null, null]));
    assert!(read_after(&answer(json!([bad.clone()]))).is_err());
    bad = finding(json!(null));
    bad["fix"] = json!([true, null, []]);
    assert!(read_after(&answer(json!([bad]))).is_err());
    assert!(read_after(&answer(json!([["r", "error", "m", "p"]]))).is_err());
}
