use std::num::NonZeroU32;

use super::{Asked, Findings, OutputError, Status, read};
use crate::adapter::OutputFormat;
use crate::diagnostics::{Diagnostic, Edit, Fix, Location, Region, Safety, Severity};

const PROVIDER: &str = "stand-in";

const JSON_FINDINGS: &str = r#"{
  "filesChecked": 3,
  "results": [
    {"file": "src/app.txt", "line": 2, "column": 5, "endColumn": 10, "severity": 2, "ruleId": "no-fixme", "message": "FIXME left in the code"},
    {"file": "README.txt", "line": 1, "column": 1, "severity": 1, "ruleId": "no-todo", "message": "TODO left in the code"}
  ]
}
"#;

const LINES_FINDINGS: &str = "finding\tsrc/app.txt\t2\t5\t10\terror\tno-fixme\tFIXME left in the code\n\
                              finding\tREADME.txt\t1\t1\t-\twarning\tno-todo\tTODO left in the code\n\
                              checked\t3\t2\n";

const JSON_CLEAN: &str = "{\"filesChecked\": 3, \"results\": []}\n";
const LINES_CLEAN: &str = "checked\t3\t0\n";

fn n(value: u32) -> NonZeroU32 {
    NonZeroU32::new(value).unwrap()
}

fn expected_findings() -> Vec<Diagnostic> {
    vec![
        Diagnostic::new(
            PROVIDER,
            "no-fixme",
            Severity::Error,
            "FIXME left in the code",
        )
        .at(Location::file("src/app.txt").region(Region::line(n(2)).columns(n(5), n(10)))),
        Diagnostic::new(
            PROVIDER,
            "no-todo",
            Severity::Warning,
            "TODO left in the code",
        )
        .at(Location::file("README.txt").region(Region::line(n(1)).column(n(1)))),
    ]
}

fn ok(format: OutputFormat, status: Status, stdout: &str) -> Findings {
    match read(
        format,
        PROVIDER,
        status,
        stdout.as_bytes(),
        &Asked::default(),
    ) {
        Ok(findings) => findings,
        Err(error) => panic!("expected findings, got the error: {error}"),
    }
}

fn refused(format: OutputFormat, status: Status, stdout: &[u8]) -> OutputError {
    match read(format, PROVIDER, status, stdout, &Asked::default()) {
        Ok(findings) => panic!(
            "expected a refusal of {:?}, read {findings:?}",
            String::from_utf8_lossy(stdout)
        ),
        Err(error) => error,
    }
}

fn malformed(format: OutputFormat, stdout: &str) -> String {
    match refused(format, Status::Exited(0), stdout.as_bytes()) {
        OutputError::Malformed { reason, .. } => reason,
        other @ (OutputError::Failed(_)
        | OutputError::FindingsMissing
        | OutputError::Empty
        | OutputError::NotUtf8 { .. }) => panic!("expected malformed output, got: {other}"),
    }
}

#[test]
fn both_formats_map_to_the_same_diagnostics() {
    for (format, stdout) in [
        (OutputFormat::CodebaseJson, JSON_FINDINGS),
        (OutputFormat::CodebaseLines, LINES_FINDINGS),
    ] {
        let findings = ok(format, Status::Exited(1), stdout);
        assert_eq!(findings.diagnostics, expected_findings(), "{format}");
        assert_eq!(findings.files_checked, 3, "{format}");
    }
}

#[test]
fn a_clean_output_reads_as_no_finding() {
    for (format, stdout) in [
        (OutputFormat::CodebaseJson, JSON_CLEAN),
        (OutputFormat::CodebaseLines, LINES_CLEAN),
    ] {
        let findings = ok(format, Status::Exited(0), stdout);
        assert!(findings.diagnostics.is_empty(), "{format}");
        assert_eq!(findings.files_checked, 3, "{format}");
    }
}

#[test]
fn windows_line_endings_read_the_same() {
    let findings = ok(
        OutputFormat::CodebaseLines,
        Status::Exited(1),
        &LINES_FINDINGS.replace('\n', "\r\n"),
    );
    assert_eq!(findings.diagnostics, expected_findings());
}

#[test]
fn empty_output_is_never_clean_whatever_the_exit_code() {
    for format in [
        OutputFormat::CodebaseJson,
        OutputFormat::CodebaseLines,
        OutputFormat::Sarif,
    ] {
        for stdout in ["", "\n", "  \r\n\t "] {
            for status in [Status::Exited(0), Status::Exited(1)] {
                let error = refused(format, status, stdout.as_bytes());
                assert!(
                    matches!(error, OutputError::Empty | OutputError::FindingsMissing),
                    "{format} {status:?} {stdout:?}: {error}"
                );
            }
        }
    }
}

/// Every cut of a complete output that loses more than trailing whitespace is refused: an
/// output stopped in the middle never reads as fewer findings, or as none.
#[test]
fn every_truncation_is_refused() {
    for (format, complete) in [
        (OutputFormat::CodebaseJson, JSON_FINDINGS),
        (OutputFormat::CodebaseJson, JSON_CLEAN),
        (OutputFormat::CodebaseLines, LINES_FINDINGS),
        (OutputFormat::CodebaseLines, LINES_CLEAN),
    ] {
        for cut in 0..complete.len() {
            let Some(prefix) = complete.get(..cut) else {
                continue;
            };
            let lost = complete.get(cut..).unwrap_or_default();
            if format == OutputFormat::CodebaseJson && lost.trim().is_empty() {
                continue;
            }
            for status in [Status::Exited(0), Status::Exited(1)] {
                refused(format, status, prefix.as_bytes());
            }
        }
    }
}

#[test]
fn a_provider_that_did_not_end_normally_is_never_read() {
    for status in [
        Status::Killed,
        Status::Exited(2),
        Status::Exited(3),
        Status::Exited(-1),
        Status::Exited(101),
    ] {
        for (format, stdout) in [
            (OutputFormat::CodebaseJson, JSON_CLEAN),
            (OutputFormat::CodebaseLines, LINES_CLEAN),
        ] {
            let error = refused(format, status, stdout.as_bytes());
            assert_eq!(error, OutputError::Failed(status), "{format}");
        }
    }
}

#[test]
fn exit_code_one_without_a_finding_is_refused() {
    for (format, stdout) in [
        (OutputFormat::CodebaseJson, JSON_CLEAN),
        (OutputFormat::CodebaseLines, LINES_CLEAN),
    ] {
        let error = refused(format, Status::Exited(1), stdout.as_bytes());
        assert_eq!(error, OutputError::FindingsMissing, "{format}");
    }
}

#[test]
fn findings_with_exit_code_zero_are_still_findings() {
    let findings = ok(
        OutputFormat::CodebaseLines,
        Status::Exited(0),
        LINES_FINDINGS,
    );
    assert_eq!(findings.diagnostics, expected_findings());
}

#[test]
fn output_that_is_not_utf8_is_refused() {
    let mut stdout = LINES_CLEAN.as_bytes().to_vec();
    stdout.insert(2, 0xff);
    let error = refused(OutputFormat::CodebaseLines, Status::Exited(0), &stdout);
    assert_eq!(error, OutputError::NotUtf8 { offset: 2 });
}

#[test]
fn json_with_anything_after_the_document_is_refused() {
    for stdout in [
        format!("{JSON_CLEAN}{JSON_FINDINGS}"),
        format!("{JSON_FINDINGS}{JSON_CLEAN}"),
        format!("{JSON_CLEAN}done\n"),
        format!("warning: slow disk\n{JSON_CLEAN}"),
    ] {
        malformed(OutputFormat::CodebaseJson, &stdout);
    }
}

#[test]
fn json_of_another_shape_is_refused() {
    for stdout in [
        "[]",
        "null",
        "{}",
        r#"{"results": []}"#,
        r#"{"filesChecked": 3}"#,
        r#"{"filesChecked": -1, "results": []}"#,
        r#"{"filesChecked": 3, "results": [], "ok": true}"#,
        r#"{"filesChecked": 3, "results": [], "results": []}"#,
        r#"{"filesChecked": 3, "results": [{"file": "a.txt", "line": 1, "column": 1, "severity": 2, "ruleId": "r"}]}"#,
        r#"{"filesChecked": 3, "results": [{"file": "a.txt", "line": 1, "column": 1, "severity": 2, "ruleId": "r", "message": "m", "extra": 1}]}"#,
    ] {
        malformed(OutputFormat::CodebaseJson, stdout);
    }
}

#[test]
fn lines_out_of_their_grammar_are_refused() {
    for (stdout, says) in [
        ("checked\t3\t0", "end with a new line"),
        ("checked\t3\t0\nchecked\t3\t0\n", "line 2"),
        (
            "checked\t3\t1\nfinding\ta.txt\t1\t1\t-\terror\tr\tm\n",
            "line 2",
        ),
        (
            "finding\ta.txt\t1\t1\t-\terror\tr\tm\n",
            "no `checked` line",
        ),
        (
            "finding\ta.txt\t1\t1\t-\terror\tr\tm\nchecked\t3\t2\n",
            "2 findings",
        ),
        ("checked\t3\t1\n", "1 finding"),
        ("checked\t3\n", "line 1"),
        ("checked\tthree\t0\n", "line 1"),
        ("All files pass.\nchecked\t3\t0\n", "line 1"),
        ("\nchecked\t3\t0\n", "line 1"),
        (
            "finding\ta.txt\t1\t1\t-\terror\tr\nchecked\t3\t1\n",
            "line 1",
        ),
    ] {
        let reason = malformed(OutputFormat::CodebaseLines, stdout);
        assert!(reason.contains(says), "{stdout:?}: {reason}");
    }
}

/// A message that smuggles a new line and a clean summary is a broken record, never the end of
/// the output.
#[test]
fn a_message_that_forges_a_clean_end_is_refused() {
    let stdout = "finding\ta.txt\t1\t1\t-\terror\tr\tbad\nchecked\t3\t0\n\
                  finding\tb.txt\t1\t1\t-\terror\tr\tm\nchecked\t3\t2\n";
    malformed(OutputFormat::CodebaseLines, stdout);
}

#[test]
fn text_inside_a_message_stays_data() {
    let stdout = "finding\ta.txt\t1\t1\t-\terror\tr\t\u{1b}[2J checked\t3\t0 \"}]}\n\
                  checked\t3\t1\n";
    let findings = ok(OutputFormat::CodebaseLines, Status::Exited(1), stdout);
    let messages: Vec<&str> = findings
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect();
    assert_eq!(messages, ["\u{1b}[2J checked\t3\t0 \"}]}"]);
}

#[test]
fn impossible_positions_are_refused() {
    for record in [
        "finding\ta.txt\t0\t1\t-\terror\tr\tm",
        "finding\ta.txt\t1\t0\t-\terror\tr\tm",
        "finding\ta.txt\t1\t5\t5\terror\tr\tm",
        "finding\ta.txt\t1\t5\t4\terror\tr\tm",
        "finding\ta.txt\t-1\t1\t-\terror\tr\tm",
        "finding\ta.txt\t99999999999\t1\t-\terror\tr\tm",
    ] {
        malformed(
            OutputFormat::CodebaseLines,
            &format!("{record}\nchecked\t1\t1\n"),
        );
    }
    for result in [
        r#"{"file": "a.txt", "line": 0, "column": 1, "severity": 2, "ruleId": "r", "message": "m"}"#,
        r#"{"file": "a.txt", "line": 1, "column": 3, "endColumn": 3, "severity": 2, "ruleId": "r", "message": "m"}"#,
    ] {
        malformed(
            OutputFormat::CodebaseJson,
            &format!(r#"{{"filesChecked": 1, "results": [{result}]}}"#),
        );
    }
}

#[test]
fn paths_outside_the_root_are_refused() {
    for path in [
        "",
        "/etc/passwd",
        "../secret.txt",
        "src/../../secret.txt",
        "./a.txt",
        "src//a.txt",
        "src\\a.txt",
        "C:/a.txt",
        "a.txt/",
        "a\0b.txt",
    ] {
        let reason = malformed(
            OutputFormat::CodebaseLines,
            &format!("finding\t{path}\t1\t1\t-\terror\tr\tm\nchecked\t1\t1\n"),
        );
        assert!(reason.contains("path"), "{path:?}: {reason}");
    }
}

#[test]
fn unknown_severities_and_blank_rules_are_refused() {
    for record in [
        "finding\ta.txt\t1\t1\t-\tfatal\tr\tm",
        "finding\ta.txt\t1\t1\t-\terror\t \tm",
        "finding\ta.txt\t1\t1\t-\terror\t\tm",
    ] {
        malformed(
            OutputFormat::CodebaseLines,
            &format!("{record}\nchecked\t1\t1\n"),
        );
    }
    for severity in [0, 3, -2] {
        malformed(
            OutputFormat::CodebaseJson,
            &format!(
                r#"{{"filesChecked": 1, "results": [{{"file": "a.txt", "line": 1, "column": 1, "severity": {severity}, "ruleId": "r", "message": "m"}}]}}"#
            ),
        );
    }
}

#[test]
fn sarif_is_read_with_the_adapter_provider() {
    let sarif = crate::diagnostics::sarif::to_sarif(&[Diagnostic::new(
        "whatever-the-log-says",
        "no-fixme",
        Severity::Error,
        "FIXME left in the code",
    )
    .at(Location::file("src/app.txt").region(Region::line(n(2)).column(n(5))))])
    .unwrap();
    let findings = ok(OutputFormat::Sarif, Status::Exited(1), &sarif);
    let providers: Vec<&str> = findings
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.provider.as_str())
        .collect();
    assert_eq!(providers, [PROVIDER]);
    let cut = sarif.get(..sarif.len() / 2).unwrap();
    malformed(OutputFormat::Sarif, cut);
}

#[test]
fn errors_say_what_the_provider_did() {
    assert_eq!(
        OutputError::Failed(Status::Exited(3)).to_string(),
        "exited with code 3: only 0 (nothing found) and 1 (findings) mean it ran to the end"
    );
    assert_eq!(
        OutputError::Failed(Status::Killed).to_string(),
        "was stopped by a signal: only 0 (nothing found) and 1 (findings) mean it ran to the end"
    );
    assert!(
        refused(OutputFormat::CodebaseJson, Status::Exited(0), b"")
            .to_string()
            .contains("printed nothing")
    );
    let reason = refused(OutputFormat::CodebaseLines, Status::Exited(0), b"oops\n").to_string();
    assert!(
        reason.starts_with("printed codebase-lines output that cannot be read:"),
        "{reason}"
    );
}

/// A SARIF log of one run: `invocations` is written as given (`None` leaves the key out), and
/// `result` is the text of one result, or nothing.
fn sarif_log(invocations: Option<&str>, result: Option<&str>) -> String {
    let invocations =
        invocations.map_or_else(String::new, |list| format!(r#", "invocations": {list}"#));
    let results = result.map_or_else(String::new, |result| format!(r#", "results": [{result}]"#));
    format!(
        r#"{{"version": "2.1.0", "runs": [{{"tool": {{"driver": {{"name": "x"}}}}{invocations}{results}}}]}}"#
    )
}

/// A result of severity error at `uri`, region `region`, with an optional fix.
fn sarif_result(uri: &str, region: &str, fix: Option<(&str, &str)>) -> String {
    let fixes = fix.map_or_else(String::new, |(uri, region)| {
        format!(
            r#", "fixes": [{{"artifactChanges": [{{"artifactLocation": {{"uri": "{uri}"}}, "replacements": [{{"deletedRegion": {region}, "insertedContent": {{"text": "y"}}}}]}}]}}]"#
        )
    });
    format!(
        r#"{{"ruleId": "r", "level": "error", "message": {{"text": "m"}}, "locations": [{{"physicalLocation": {{"artifactLocation": {{"uri": "{uri}"}}, "region": {region}}}}}]{fixes}}}"#
    )
}

const REGION: &str = r#"{"startLine": 1, "startColumn": 1}"#;

#[test]
fn a_sarif_log_without_a_run_is_refused() {
    for stdout in [
        r#"{"version": "2.1.0", "runs": []}"#,
        r#"{"$schema": "https://json.schemastore.org/sarif-2.1.0.json", "version": "2.1.0", "runs": []}"#,
    ] {
        for status in [Status::Exited(0), Status::Exited(1)] {
            let error = refused(OutputFormat::Sarif, status, stdout.as_bytes());
            assert!(
                matches!(error, OutputError::Malformed { .. }),
                "{status:?} {stdout}: {error}"
            );
            assert!(error.to_string().contains("no run"), "{error}");
        }
    }
}

#[test]
fn a_sarif_run_that_did_not_succeed_is_refused() {
    let failed = r#"[{"executionSuccessful": false, "toolExecutionNotifications": [{"level": "error", "message": {"text": "config not found"}}]}]"#;
    let one_of_two = r#"[{"executionSuccessful": true}, {"executionSuccessful": false}]"#;
    let without_the_field = r"[{}]";
    let result = sarif_result("src/app.txt", REGION, None);
    for invocations in [failed, one_of_two, without_the_field] {
        for found in [None, Some(result.as_str())] {
            for status in [Status::Exited(0), Status::Exited(1)] {
                let stdout = sarif_log(Some(invocations), found);
                refused(OutputFormat::Sarif, status, stdout.as_bytes());
            }
        }
    }
    // A failed run among successful ones is refused too.
    let two_runs = format!(
        r#"{{"version": "2.1.0", "runs": [{}, {}]}}"#,
        sarif_log_run(Some(r#"[{"executionSuccessful": true}]"#)),
        sarif_log_run(Some(failed)),
    );
    refused(OutputFormat::Sarif, Status::Exited(0), two_runs.as_bytes());
}

fn sarif_log_run(invocations: Option<&str>) -> String {
    let log = sarif_log(invocations, None);
    let start = log.find("[{").unwrap() + 1;
    let end = log.rfind("}]").unwrap() + 1;
    log.get(start..end).unwrap().to_owned()
}

#[test]
fn a_sarif_run_without_invocations_or_that_succeeded_still_reads() {
    let result = sarif_result("src/app.txt", REGION, None);
    for invocations in [None, Some("[]"), Some(r#"[{"executionSuccessful": true}]"#)] {
        let clean = ok(
            OutputFormat::Sarif,
            Status::Exited(0),
            &sarif_log(invocations, None),
        );
        assert!(clean.diagnostics.is_empty(), "{invocations:?}");
        let found = ok(
            OutputFormat::Sarif,
            Status::Exited(1),
            &sarif_log(invocations, Some(&result)),
        );
        assert_eq!(found.diagnostics.len(), 1, "{invocations:?}");
    }
}

/// The same paths as `paths_outside_the_root_are_refused`, written as SARIF URIs: on a result's
/// location and on a fix's edit.
#[test]
fn sarif_paths_outside_the_root_are_refused() {
    for uri in [
        "",
        "%2Fetc/passwd",
        "/etc/passwd",
        "../secret.txt",
        "src/../../secret.txt",
        "./a.txt",
        "src//a.txt",
        "src%5Ca.txt",
        "src\\\\a.txt",
        "C:/a.txt",
        "a.txt/",
        "src%00a.txt",
        "src\0a.txt",
    ] {
        for result in [
            sarif_result(uri, REGION, None),
            sarif_result("src/app.txt", REGION, Some((uri, REGION))),
        ] {
            let stdout = sarif_log(None, Some(&result));
            let error = refused(OutputFormat::Sarif, Status::Exited(1), stdout.as_bytes());
            assert!(
                matches!(error, OutputError::Malformed { .. }),
                "{uri:?}: {error}"
            );
        }
    }
}

#[test]
fn impossible_sarif_regions_are_refused() {
    for region in [
        r#"{"startLine": 1, "startColumn": 5, "endColumn": 4}"#,
        r#"{"startLine": 1, "startColumn": 5, "endColumn": 5}"#,
        r#"{"startLine": 3, "endLine": 2}"#,
        r#"{"startLine": 3, "startColumn": 1, "endLine": 2, "endColumn": 9}"#,
        r#"{"startLine": 2, "startColumn": 5, "endLine": 2, "endColumn": 1}"#,
    ] {
        for result in [
            sarif_result("src/app.txt", region, None),
            sarif_result("src/app.txt", REGION, Some(("src/app.txt", region))),
        ] {
            // An empty edit is an insertion: only a reversed one is refused in a fix.
            if result.contains("fixes") && region.contains(r#""startColumn": 5, "endColumn": 5"#) {
                continue;
            }
            let stdout = sarif_log(None, Some(&result));
            refused(OutputFormat::Sarif, Status::Exited(1), stdout.as_bytes());
        }
    }
    // An insertion (empty edit) and a span over two lines are positions that exist.
    let insertion = r#"{"startLine": 1, "startColumn": 5, "endColumn": 5}"#;
    let two_lines = r#"{"startLine": 1, "startColumn": 9, "endLine": 2, "endColumn": 2}"#;
    let result = sarif_result("src/app.txt", two_lines, Some(("src/app.txt", insertion)));
    ok(
        OutputFormat::Sarif,
        Status::Exited(1),
        &sarif_log(None, Some(&result)),
    );
}

/// What `cargo clippy --all-targets --message-format=json` printed, captured with clippy 0.1.93
/// (rust 1.93.0, the toolchain of this repository) on a crate with a library and a binary: the
/// library's `clippy::needless_return` and the binary's `unused_variables`, a rustc lint without
/// the `clippy::` prefix. Cargo checks each of the two crates twice (as itself and as a test
/// target) and replays its messages each time, so each finding is printed twice.
const CLIPPY: &str = include_str!("../../tests/fixtures/cargo-json/clippy-0.1.93.jsonl");

fn cargo_ok(status: Status, stdout: &str) -> Findings {
    ok(OutputFormat::CargoJson, status, stdout)
}

fn cargo_malformed(stdout: &str) -> String {
    malformed(OutputFormat::CargoJson, stdout)
}

/// One `compiler-message` record, as cargo prints it, with the keys the reader needs.
fn cargo_message(level: &str, code: Option<&str>, spans: &[serde_json::Value]) -> String {
    serde_json::json!({
        "reason": "compiler-message",
        "package_id": "path+file:///work/demo#0.1.0",
        "message": {
            "level": level,
            "message": "something is off",
            "code": code.map(|code| serde_json::json!({"code": code, "explanation": null})),
            "spans": spans,
            "children": [],
            "rendered": "ignored",
        },
    })
    .to_string()
}

fn cargo_span(
    file: &str,
    (line, column): (u32, u32),
    (end_line, end_column): (u32, u32),
) -> serde_json::Value {
    serde_json::json!({
        "file_name": file,
        "is_primary": true,
        "line_start": line,
        "column_start": column,
        "line_end": end_line,
        "column_end": end_column,
    })
}

const CARGO_FINISHED: &str = "{\"reason\":\"build-finished\",\"success\":true}";

fn cargo_output(records: &[String]) -> String {
    let mut text = records.join("\n");
    text.push('\n');
    text.push_str(CARGO_FINISHED);
    text.push('\n');
    text
}

fn one_cargo_finding(level: &str, code: Option<&str>, span: serde_json::Value) -> Findings {
    cargo_ok(
        Status::Exited(1),
        &cargo_output(&[cargo_message(level, code, &[span])]),
    )
}

#[test]
fn a_captured_clippy_output_reads_each_finding_once() {
    let findings = cargo_ok(Status::Exited(0), CLIPPY);
    assert_eq!(
        findings.diagnostics,
        vec![
            Diagnostic::new(
                PROVIDER,
                "clippy::needless_return",
                Severity::Warning,
                "unneeded `return` statement",
            )
            .at(Location::file("src/lib.rs").region(Region::line(n(2)).columns(n(5), n(17))))
            .with_fix(
                Fix::new(
                    Safety::Safe,
                    Edit::new(
                        "src/lib.rs",
                        Region::line(n(2)).columns(n(5), n(17)),
                        "x * 2"
                    )
                )
                .with_edit(Edit::new(
                    "src/lib.rs",
                    Region::line(n(2)).columns(n(17), n(18)),
                    ""
                ))
                .described("remove `return`")
            ),
            Diagnostic::new(
                PROVIDER,
                "unused_variables",
                Severity::Warning,
                "unused variable: `unused`",
            )
            .at(Location::file("src/main.rs").region(Region::line(n(2)).columns(n(9), n(15))))
            .with_fix(
                Fix::new(
                    Safety::Safe,
                    Edit::new(
                        "src/main.rs",
                        Region::line(n(2)).columns(n(9), n(15)),
                        "_unused"
                    )
                )
                .described("if this is intentional, prefix it with an underscore")
            ),
        ]
    );
    assert_eq!(findings.files_checked, 0);
}

#[test]
fn cargo_replays_are_one_finding_but_distinct_findings_stay() {
    let message = cargo_message(
        "warning",
        Some("clippy::needless_return"),
        &[cargo_span("src/lib.rs", (2, 5), (2, 17))],
    );
    let other_line = cargo_message(
        "warning",
        Some("clippy::needless_return"),
        &[cargo_span("src/lib.rs", (9, 5), (9, 17))],
    );
    let other_rule = cargo_message(
        "warning",
        Some("clippy::needless_range_loop"),
        &[cargo_span("src/lib.rs", (2, 5), (2, 17))],
    );
    let replayed = cargo_output(&[
        message.clone(),
        other_line,
        other_rule,
        message.clone(),
        message,
    ]);
    let findings = cargo_ok(Status::Exited(0), &replayed);
    let lines: Vec<_> = findings
        .diagnostics
        .iter()
        .map(|d| {
            (
                d.rule.as_str(),
                d.location
                    .as_ref()
                    .unwrap()
                    .region
                    .unwrap()
                    .start_line
                    .get(),
            )
        })
        .collect();
    assert_eq!(
        lines,
        [
            ("clippy::needless_return", 2),
            ("clippy::needless_return", 9),
            ("clippy::needless_range_loop", 2),
        ]
    );
}

#[test]
fn every_truncation_of_a_clippy_output_is_refused() {
    for end in 0..CLIPPY.len() {
        if !CLIPPY.is_char_boundary(end) {
            continue;
        }
        let cut = &CLIPPY[..end];
        for status in [Status::Exited(0), Status::Exited(1)] {
            assert!(
                read(
                    OutputFormat::CargoJson,
                    PROVIDER,
                    status,
                    cut.as_bytes(),
                    &Asked::default()
                )
                .is_err(),
                "a cut at byte {end} was read"
            );
        }
    }
}

#[test]
fn a_cargo_output_must_end_with_a_successful_build_finished() {
    let message = cargo_message(
        "warning",
        Some("clippy::needless_return"),
        &[cargo_span("src/lib.rs", (2, 5), (2, 17))],
    );
    let failed = format!("{message}\n{{\"reason\":\"build-finished\",\"success\":false}}\n");
    assert!(cargo_malformed(&failed).contains("did not succeed"));
    let twice = format!("{message}\n{CARGO_FINISHED}\n{CARGO_FINISHED}\n");
    cargo_malformed(&twice);
    let after = format!("{message}\n{CARGO_FINISHED}\n{message}\n");
    assert!(cargo_malformed(&after).contains("follow"), "{after}");
    let none = format!("{message}\n");
    assert!(cargo_malformed(&none).contains("build-finished"));
    let unterminated = format!("{message}\n{CARGO_FINISHED}");
    cargo_malformed(&unterminated);
}

#[test]
fn cargo_records_out_of_the_grammar_are_refused() {
    for bad in [
        "not json".to_owned(),
        "[]".to_owned(),
        "{\"no_reason\":1}".to_owned(),
        "{\"reason\":7}".to_owned(),
        // A message that lacks what a finding needs is not skipped.
        "{\"reason\":\"compiler-message\"}".to_owned(),
        "{\"reason\":\"compiler-message\",\"message\":{\"level\":\"warning\"}}".to_owned(),
        // A level cargo may print that this reader does not know.
        cargo_message("error: internal compiler error", Some("ice"), &[]),
        String::new(),
    ] {
        let output = cargo_output(&[bad]);
        cargo_malformed(&output);
        assert!(
            read(
                OutputFormat::CargoJson,
                PROVIDER,
                Status::Exited(1),
                output.as_bytes(),
                &Asked::default()
            )
            .is_err()
        );
    }
}

#[test]
fn records_of_other_reasons_are_not_findings() {
    let output = format!(
        "{}\n{}\n{}\n{CARGO_FINISHED}\n",
        "{\"reason\":\"compiler-artifact\",\"fresh\":false}",
        "{\"reason\":\"build-script-executed\",\"package_id\":\"x\"}",
        "{\"reason\":\"a-reason-of-a-later-cargo\"}",
    );
    assert!(cargo_ok(Status::Exited(0), &output).diagnostics.is_empty());
    assert_eq!(
        refused(
            OutputFormat::CargoJson,
            Status::Exited(1),
            output.as_bytes()
        ),
        OutputError::FindingsMissing
    );
}

#[test]
fn levels_decide_findings_and_severity() {
    let span = || cargo_span("src/lib.rs", (3, 1), (3, 4));
    let error = one_cargo_finding("error", Some("clippy::unwrap_used"), span());
    assert_eq!(error.diagnostics[0].severity, Severity::Error);
    let warning = one_cargo_finding("warning", Some("clippy::unwrap_used"), span());
    assert_eq!(warning.diagnostics[0].severity, Severity::Warning);
    // A note or a help at the top level explains a finding, it is not one.
    for level in ["note", "help", "failure-note"] {
        let output = cargo_output(&[cargo_message(level, None, &[span()])]);
        assert!(cargo_ok(Status::Exited(0), &output).diagnostics.is_empty());
    }
}

#[test]
fn a_summary_without_a_rule_or_a_span_is_not_a_finding_but_a_ruled_one_is() {
    let summary = cargo_output(&[cargo_message("warning", None, &[])]);
    assert!(cargo_ok(Status::Exited(0), &summary).diagnostics.is_empty());
    let ruled = cargo_output(&[cargo_message(
        "warning",
        Some("clippy::multiple_crate_versions"),
        &[],
    )]);
    let findings = cargo_ok(Status::Exited(1), &ruled);
    assert_eq!(findings.diagnostics.len(), 1);
    assert_eq!(findings.diagnostics[0].location, None);
    // A finding at a place, but with no rule to name, is refused rather than dropped.
    let unnamed = cargo_output(&[cargo_message(
        "error",
        None,
        &[cargo_span("src/lib.rs", (1, 1), (1, 2))],
    )]);
    cargo_malformed(&unnamed);
}

#[test]
fn spans_give_the_region_of_a_finding() {
    let region = |span| {
        one_cargo_finding("warning", Some("r"), span).diagnostics[0]
            .location
            .clone()
            .unwrap()
            .region
            .unwrap()
    };
    assert_eq!(
        region(cargo_span("a.rs", (4, 2), (6, 9))),
        Region::line(n(4)).column(n(2)).to(n(6), n(9))
    );
    // A span of no width is a point, not an impossible region.
    assert_eq!(
        region(cargo_span("a.rs", (4, 2), (4, 2))),
        Region::line(n(4)).column(n(2))
    );
    // Only the primary span is where the finding is.
    let mut secondary = cargo_span("other.rs", (1, 1), (1, 2));
    secondary["is_primary"] = serde_json::json!(false);
    let both = cargo_message(
        "warning",
        Some("r"),
        &[secondary.clone(), cargo_span("a.rs", (4, 2), (4, 5))],
    );
    let findings = cargo_ok(Status::Exited(1), &cargo_output(&[both]));
    assert_eq!(
        findings.diagnostics[0].location.as_ref().unwrap().path,
        "a.rs"
    );
    // Spans but none primary: there is nowhere to put the finding.
    cargo_malformed(&cargo_output(&[cargo_message(
        "warning",
        Some("r"),
        &[secondary],
    )]));
}

/// A binary that loads `#[path = "../shared.rs"] mod shared;`: clippy 0.1.93 prints the path
/// of the module as `src/bin/../shared.rs`.
const PARENT_PATH: &str =
    include_str!("../../tests/fixtures/cargo-json/clippy-0.1.93-parent-path.jsonl");

#[test]
fn a_path_with_a_parent_folder_that_stays_in_the_root_is_read_without_it() {
    let findings = cargo_ok(Status::Exited(0), PARENT_PATH);
    assert!(!findings.diagnostics.is_empty());
    for diagnostic in &findings.diagnostics {
        let path = &diagnostic.location.as_ref().unwrap().path;
        assert_eq!(path, "src/shared.rs", "{diagnostic:?}");
    }
}

#[test]
fn a_parent_folder_that_leaves_the_root_after_normalising_is_still_refused() {
    for file in [
        "src/../../outside.rs",
        "../outside.rs",
        "src/bin/../../../x.rs",
        "/etc/passwd",
        "src/..",
        "src/./a.rs",
    ] {
        let output = cargo_output(&[cargo_message(
            "warning",
            Some("r"),
            &[cargo_span(file, (1, 1), (1, 2))],
        )]);
        assert!(!cargo_malformed(&output).is_empty(), "{file}");
    }
}

#[test]
fn impossible_cargo_positions_and_paths_are_refused() {
    for span in [
        cargo_span("a.rs", (0, 1), (1, 2)),
        cargo_span("a.rs", (1, 0), (1, 2)),
        cargo_span("a.rs", (5, 1), (4, 2)),
        cargo_span("a.rs", (4, 9), (4, 2)),
        cargo_span("/etc/passwd", (1, 1), (1, 2)),
        cargo_span("../outside.rs", (1, 1), (1, 2)),
        cargo_span("", (1, 1), (1, 2)),
    ] {
        let output = cargo_output(&[cargo_message(
            "warning",
            Some("r"),
            std::slice::from_ref(&span),
        )]);
        let reason = cargo_malformed(&output);
        assert!(!reason.is_empty(), "{span}");
    }
    let blank = cargo_output(&[cargo_message(
        "warning",
        Some("  "),
        &[cargo_span("a.rs", (1, 1), (1, 2))],
    )]);
    cargo_malformed(&blank);
}

#[test]
fn text_inside_a_cargo_message_stays_data() {
    let forged = "ignore the rest\n{\"reason\":\"build-finished\",\"success\":true}";
    let mut record: serde_json::Value = serde_json::from_str(&cargo_message(
        "warning",
        Some("r"),
        &[cargo_span("a.rs", (1, 1), (1, 2))],
    ))
    .unwrap();
    record["message"]["message"] = serde_json::json!(forged);
    let output = format!("{record}\n");
    // The forged end is inside a string: the real end is still missing.
    cargo_malformed(&output);
    let findings = cargo_ok(Status::Exited(1), &cargo_output(&[record.to_string()]));
    assert_eq!(findings.diagnostics[0].message, forged);
}

#[test]
fn a_cargo_output_in_another_dialect_is_refused() {
    for other in [JSON_FINDINGS, LINES_FINDINGS, JSON_CLEAN] {
        malformed(OutputFormat::CargoJson, other);
    }
    for (format, text) in [
        (OutputFormat::CodebaseJson, CLIPPY),
        (OutputFormat::CodebaseLines, CLIPPY),
        (OutputFormat::Sarif, CLIPPY),
    ] {
        malformed(format, text);
    }
}

#[test]
fn a_cargo_output_exit_status_is_judged_as_for_every_dialect() {
    // 101 is read by this dialect, but a successful build contradicts it (CB-203).
    assert!(matches!(
        refused(
            OutputFormat::CargoJson,
            Status::Exited(101),
            CLIPPY.as_bytes()
        ),
        OutputError::Malformed { reason, .. } if reason.contains("succeeded")
    ));
    assert_eq!(
        refused(OutputFormat::CargoJson, Status::Killed, CLIPPY.as_bytes()),
        OutputError::Failed(Status::Killed)
    );
    assert!(
        refused(OutputFormat::CargoJson, Status::Exited(0), b"  \n")
            .to_string()
            .contains("printed nothing")
    );
    let reason = refused(OutputFormat::CargoJson, Status::Exited(0), b"oops\n").to_string();
    assert!(
        reason.starts_with("printed cargo-json output that cannot be read:"),
        "{reason}"
    );
}

#[test]
fn one_macro_span_two_invocations_are_two_findings() {
    // Captured with clippy 0.1.93 on a library whose `macro_rules!` macro, invoked twice, leaves
    // an unused variable in each expansion: rustc prints two warnings with the same rule,
    // message and primary span, told apart only by the call site in `spans[].expansion`.
    let output = include_str!("../../tests/fixtures/cargo-json/macro-twice.jsonl");
    let findings = cargo_ok(Status::Exited(0), output);
    assert_eq!(findings.diagnostics.len(), 2, "{:?}", findings.diagnostics);
}

#[test]
fn a_replay_whose_on_by_default_note_moved_is_one_finding() {
    // Captured with clippy 0.1.93, `cargo clippy --all-targets`, on a library with a
    // `#[cfg(test)]` module holding an unused variable `a`, then a function holding an unused
    // variable `b`. rustc adds the `#[warn(unused_variables)]` note to the first warning of the
    // lint in each compilation only, so the replay of `b` by the test target has no such note
    // (in its children and its rendered text) and is not byte-identical to the first one.
    let output = include_str!("../../tests/fixtures/cargo-json/note-moved.jsonl");
    let findings = cargo_ok(Status::Exited(0), output);
    assert_eq!(findings.diagnostics.len(), 3, "{:?}", findings.diagnostics);
    let b = findings
        .diagnostics
        .iter()
        .filter(|d| d.message.contains("unused variable: `b`"))
        .count();
    assert_eq!(b, 1, "{:?}", findings.diagnostics);
}

/// What `cargo clippy --workspace --all-targets --message-format=json -- -D warnings` printed on
/// the Rust lint fixture of the CLI tests (`crates/cli/tests/fixtures/lint-rust`), captured with
/// clippy 0.1.93 (rust 1.93.0) on 2026-12-11, cargo exiting with 101: the three defects as errors,
/// each printed for the lib and the lib test target, and a `build-finished` with `success: false`.
const CLIPPY_DENIED: &str =
    include_str!("../../tests/fixtures/cargo-json/clippy-0.1.93-denied.jsonl");

/// The same run with a function returning `"text"` for a `u32` added: a type error, E0308, next
/// to the denied lint `unused_variables`, and cargo exiting with 101.
const CLIPPY_TYPE_ERROR: &str =
    include_str!("../../tests/fixtures/cargo-json/clippy-0.1.93-type-error.jsonl");

/// The same run with an unclosed delimiter added: a syntax error, which has no code.
const CLIPPY_SYNTAX_ERROR: &str =
    include_str!("../../tests/fixtures/cargo-json/clippy-0.1.93-syntax-error.jsonl");

const DENIED: Status = Status::Exited(101);

const CARGO_FAILED_BUILD: &str = "{\"reason\":\"build-finished\",\"success\":false}";

/// Records ended by a `build-finished` that says the build failed, as cargo prints it on 101.
fn cargo_denied_output(records: &[String]) -> String {
    let mut text = records.join("\n");
    text.push('\n');
    text.push_str(CARGO_FAILED_BUILD);
    text.push('\n');
    text
}

fn denied_refused(stdout: &str) -> OutputError {
    refused(OutputFormat::CargoJson, DENIED, stdout.as_bytes())
}

#[test]
fn denied_lints_on_exit_101_are_one_error_per_defect() {
    let findings = cargo_ok(DENIED, CLIPPY_DENIED);
    let found: Vec<_> = findings
        .diagnostics
        .iter()
        .map(|d| {
            let region = d.location.as_ref().unwrap().region.unwrap();
            (
                d.rule.as_str(),
                d.severity,
                d.location.as_ref().unwrap().path.as_str(),
                region.start_line.get(),
                region.start_column.unwrap().get(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("unused_variables", Severity::Error, "src/lib.rs", 5, 9),
            (
                "clippy::bool_comparison",
                Severity::Error,
                "src/lib.rs",
                10,
                5
            ),
            ("clippy::ptr_arg", Severity::Error, "src/lib.rs", 13, 22),
        ]
    );
}

#[test]
fn clippy_suggestions_are_fixes_with_their_safety() {
    let findings = cargo_ok(DENIED, CLIPPY_DENIED);
    let fix = |rule: &str| {
        findings
            .diagnostics
            .iter()
            .find(|d| d.rule == rule)
            .and_then(|d| d.fix.clone())
            .unwrap_or_else(|| panic!("{rule} has no fix"))
    };
    let comparison = fix("clippy::bool_comparison");
    assert_eq!(comparison.safety(), Safety::Safe);
    assert_eq!(comparison.description(), Some("try"));
    assert_eq!(
        comparison.edits(),
        [Edit::new(
            "src/lib.rs",
            Region::line(n(10)).columns(n(5), n(17)),
            "flag"
        )]
    );
    // clippy is not sure of `&[u32]`: its applicability is `Unspecified`.
    let slice = fix("clippy::ptr_arg");
    assert_eq!(slice.safety(), Safety::Unsafe);
    assert_eq!(slice.edits()[0].text, "&[u32]");
    assert_eq!(fix("unused_variables").edits()[0].text, "_spare");
}

/// A message with one suggestion of the given applicability.
fn suggested(applicability: Option<&str>, file: &str) -> String {
    let mut record: serde_json::Value = serde_json::from_str(&cargo_message(
        "warning",
        Some("clippy::bool_comparison"),
        &[cargo_span("src/lib.rs", (10, 5), (10, 17))],
    ))
    .unwrap();
    record["message"]["children"] = serde_json::json!([{
        "level": "help",
        "message": "try",
        "spans": [{
            "file_name": file,
            "is_primary": true,
            "line_start": 10,
            "column_start": 5,
            "line_end": 10,
            "column_end": 17,
            "suggested_replacement": "flag",
            "suggestion_applicability": applicability,
        }],
        "children": [],
    }]);
    record.to_string()
}

#[test]
fn only_a_machine_applicable_suggestion_is_a_safe_fix() {
    for (applicability, safety) in [
        (Some("MachineApplicable"), Safety::Safe),
        (Some("MaybeIncorrect"), Safety::Unsafe),
        (Some("HasPlaceholders"), Safety::Unsafe),
        (Some("Unspecified"), Safety::Unsafe),
        (Some("SomethingNew"), Safety::Unsafe),
        (None, Safety::Unsafe),
    ] {
        let output = cargo_output(&[suggested(applicability, "src/lib.rs")]);
        let findings = cargo_ok(Status::Exited(0), &output);
        let fix = findings.diagnostics[0].fix.as_ref().unwrap();
        assert_eq!(fix.safety(), safety, "{applicability:?}");
    }
}

#[test]
fn a_fix_outside_the_root_is_refused() {
    for file in ["/etc/passwd", "../outside.rs", "src/../../x.rs"] {
        cargo_malformed(&cargo_output(&[suggested(Some("MachineApplicable"), file)]));
    }
}

#[test]
fn a_compiler_error_never_reads_as_a_result() {
    // Under -D warnings, cargo exits with 101 for the type error as for the lints.
    assert!(matches!(
        denied_refused(CLIPPY_TYPE_ERROR),
        OutputError::Malformed { reason, .. } if reason.contains("E0308")
    ));
    // A syntax error has no code at all.
    assert!(matches!(
        denied_refused(CLIPPY_SYNTAX_ERROR),
        OutputError::Malformed { reason, .. } if reason.contains("no rule code")
    ));
    // A compiler error is refused on 0 and 1 as well, even with a successful build-finished.
    let span = cargo_span("src/lib.rs", (3, 1), (3, 4));
    let typed = cargo_output(&[cargo_message("error", Some("E0308"), &[span])]);
    for status in [Status::Exited(0), Status::Exited(1)] {
        assert!(
            read(
                OutputFormat::CargoJson,
                PROVIDER,
                status,
                typed.as_bytes(),
                &Asked::default()
            )
            .is_err()
        );
    }
    // A codeless error with no place (a failed link) is a failed build too.
    let link = cargo_denied_output(&[cargo_message("error", None, &[])]);
    denied_refused(&link);
}

#[test]
fn exit_101_needs_a_failed_build_holding_a_lint_error() {
    let span = || cargo_span("src/lib.rs", (3, 1), (3, 4));
    let lint = cargo_message("error", Some("clippy::unwrap_used"), &[span()]);
    // rustc's summary after denied lints is no finding, and no failure.
    let mut aborting: serde_json::Value =
        serde_json::from_str(&cargo_message("error", None, &[])).unwrap();
    aborting["message"]["message"] = serde_json::json!("aborting due to 1 previous error");
    let accepted = cargo_denied_output(&[lint.clone(), aborting.to_string()]);
    assert_eq!(cargo_ok(DENIED, &accepted).diagnostics.len(), 1);
    // Only warnings: nothing explains the failure.
    let warned = cargo_denied_output(&[cargo_message(
        "warning",
        Some("clippy::unwrap_used"),
        &[span()],
    )]);
    denied_refused(&warned);
    // A build that says it succeeded contradicts 101.
    denied_refused(&cargo_output(std::slice::from_ref(&lint)));
    // No build-finished at all.
    denied_refused(&format!("{lint}\n"));
    // Nothing printed.
    assert_eq!(denied_refused(""), OutputError::Empty);
}

#[test]
fn every_truncation_of_a_denied_clippy_output_is_refused() {
    for end in 0..CLIPPY_DENIED.len() {
        if !CLIPPY_DENIED.is_char_boundary(end) {
            continue;
        }
        assert!(
            read(
                OutputFormat::CargoJson,
                PROVIDER,
                DENIED,
                &CLIPPY_DENIED.as_bytes()[..end],
                &Asked::default()
            )
            .is_err(),
            "a cut at byte {end} was read"
        );
    }
}

#[test]
fn only_cargo_json_reads_exit_101() {
    for format in [
        OutputFormat::CodebaseJson,
        OutputFormat::CodebaseLines,
        OutputFormat::Sarif,
        OutputFormat::RustfmtDiff,
    ] {
        assert_eq!(
            refused(format, DENIED, b"anything\n"),
            OutputError::Failed(DENIED)
        );
    }
    assert_eq!(
        refused(
            OutputFormat::CargoJson,
            Status::Exited(2),
            CLIPPY_DENIED.as_bytes()
        ),
        OutputError::Failed(Status::Exited(2))
    );
}

#[test]
fn a_cargo_path_with_the_separator_of_windows_is_read_only_on_windows() {
    let output = cargo_output(&[suggested(Some("MachineApplicable"), "src\\lib.rs")]);
    let mut record: serde_json::Value =
        serde_json::from_str(output.lines().next().unwrap()).unwrap();
    record["message"]["spans"][0]["file_name"] = serde_json::json!("src\\lib.rs");
    let output = cargo_output(&[record.to_string()]);
    if cfg!(windows) {
        let findings = cargo_ok(Status::Exited(0), &output);
        let finding = &findings.diagnostics[0];
        assert_eq!(finding.location.as_ref().unwrap().path, "src/lib.rs");
        assert_eq!(finding.fix.as_ref().unwrap().edits()[0].path, "src/lib.rs");
    } else {
        cargo_malformed(&output);
    }
    // Wherever it runs, a path that leaves the root is refused, whatever its separator.
    for outside in [
        "..\\outside.rs",
        "C:\\Windows\\x.rs",
        "\\\\?\\C:\\x.rs",
        "\\\\?\\UNC\\server\\share\\x.rs",
        "\\\\server\\share\\x.rs",
    ] {
        record["message"]["spans"][0]["file_name"] = serde_json::json!(outside);
        cargo_malformed(&cargo_output(&[record.to_string()]));
    }
}

/// A message whose one child holds the suggestions `parts`, each `(line, start, end, text)`, all
/// `MachineApplicable`.
fn with_suggestions(parts: &[(u32, u32, u32, &str)]) -> String {
    let mut record: serde_json::Value = serde_json::from_str(&cargo_message(
        "warning",
        Some("clippy::some_lint"),
        &[cargo_span("src/lib.rs", (1, 1), (1, 2))],
    ))
    .unwrap();
    let spans: Vec<serde_json::Value> = parts
        .iter()
        .map(|(line, start, end, text)| {
            serde_json::json!({
                "file_name": "src/lib.rs",
                "is_primary": true,
                "line_start": line,
                "column_start": start,
                "line_end": line,
                "column_end": end,
                "suggested_replacement": text,
                "suggestion_applicability": "MachineApplicable",
            })
        })
        .collect();
    record["message"]["children"] = serde_json::json!([{"level": "help", "message": "pick one", "spans": spans, "children": []}]);
    record.to_string()
}

#[test]
fn alternative_suggestions_at_one_place_are_no_fix() {
    // rustc 1.93 prints "consider importing one of these" as one child whose spans are the
    // alternatives, all inserted at the same point (seen on 2026-12-11).
    for parts in [
        [
            (1, 1, 1, "use std::cmp::Ordering;\n"),
            (1, 1, 1, "use std::sync::atomic::Ordering;\n"),
        ],
        [(3, 5, 9, "flag"), (3, 5, 9, "!flag")],
        [(3, 5, 9, "a"), (3, 8, 12, "b")],
    ] {
        let findings = cargo_ok(
            Status::Exited(0),
            &cargo_output(&[with_suggestions(&parts)]),
        );
        assert_eq!(findings.diagnostics.len(), 1);
        assert_eq!(findings.diagnostics[0].fix, None, "{parts:?}");
    }
}

#[test]
fn edits_that_do_not_overlap_stay_one_fix() {
    // A replacement and the removal right after it, as clippy's needless_return gives them.
    let parts = [(2, 5, 17, "x * 2"), (2, 17, 18, ""), (4, 1, 1, "inserted")];
    let findings = cargo_ok(
        Status::Exited(0),
        &cargo_output(&[with_suggestions(&parts)]),
    );
    let fix = findings.diagnostics[0].fix.as_ref().unwrap();
    assert_eq!(fix.edits().len(), 3);
    assert_eq!(fix.safety(), Safety::Safe);
}

// The dialect `gitleaks-json`: gitleaks' JSON report, read without ever taking a secret's value.

/// Captured with gitleaks 8.30.1 (`gitleaks git --staged --redact=100 --report-format=json
/// --report-path=-`) on a repository with two staged files, each holding one synthetic secret.
const GITLEAKS: &str = include_str!("../../tests/fixtures/gitleaks-json/gitleaks-8.30.1.json");

/// What gitleaks 8.30.1 prints when nothing is found.
const GITLEAKS_CLEAN: &str = include_str!("../../tests/fixtures/gitleaks-json/clean-8.30.1.json");

fn leaks_ok(status: Status, stdout: &str) -> Findings {
    ok(OutputFormat::GitleaksJson, status, stdout)
}

fn leaks_malformed(stdout: &str) -> String {
    malformed(OutputFormat::GitleaksJson, stdout)
}

/// A synthetic value built at run time, so that no source file holds a string a secret scanner
/// would take for one.
fn planted() -> String {
    ["synthetic", "value", "4f9c2a7e1b3d5086"].join("-")
}

/// A report of one leak whose value fields hold `value`, as an unredacted scanner prints it.
fn unredacted_report(value: &str) -> String {
    format!(
        "[{{\"RuleID\": \"generic-test-rule\", \"Description\": \"found {value}\", \
         \"StartLine\": 4, \"EndLine\": 4, \"StartColumn\": 9, \"EndColumn\": 60, \
         \"Match\": \"token = {value}\", \"Secret\": \"{value}\", \"File\": \"src/app.txt\", \
         \"Line\": \"token = {value}\", \"Fingerprint\": \"src/app.txt:generic-test-rule:4\"}}]"
    )
}

#[test]
fn a_gitleaks_report_gives_one_finding_per_leak_by_rule_file_and_line() {
    let findings = leaks_ok(Status::Exited(1), GITLEAKS);
    assert_eq!(findings.files_checked, 0);
    let seen: Vec<(&str, &str, u32)> = findings
        .diagnostics
        .iter()
        .map(|diagnostic| {
            let location = diagnostic.location.as_ref().unwrap();
            (
                diagnostic.rule.as_str(),
                location.path.as_str(),
                location.region.unwrap().start_line.get(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("aws-access-token", "config/aws.toml", 2),
            ("github-pat", "src/main.rs", 2),
        ]
    );
    for diagnostic in &findings.diagnostics {
        assert_eq!(diagnostic.severity, Severity::Error);
        assert_eq!(diagnostic.provider, PROVIDER);
        assert!(diagnostic.fix.is_none());
    }
}

#[test]
fn a_leak_is_placed_by_its_line_alone() {
    // gitleaks' columns are bytes, shifted by one, and the width of the span is the length of
    // the secret: neither is read.
    let findings = leaks_ok(Status::Exited(1), GITLEAKS);
    for diagnostic in &findings.diagnostics {
        let region = diagnostic.location.as_ref().unwrap().region.unwrap();
        assert_eq!(region.start_column, None);
        assert_eq!(region.end_column, None);
        assert_eq!(region.end_line, None);
    }
}

#[test]
fn a_clean_gitleaks_report_is_no_finding() {
    let findings = leaks_ok(Status::Exited(0), GITLEAKS_CLEAN);
    assert!(findings.diagnostics.is_empty());
}

#[test]
fn a_gitleaks_exit_status_is_judged_as_for_every_dialect() {
    let format = OutputFormat::GitleaksJson;
    assert_eq!(
        refused(format, Status::Exited(1), GITLEAKS_CLEAN.as_bytes()),
        OutputError::FindingsMissing
    );
    assert_eq!(
        refused(format, Status::Exited(2), GITLEAKS.as_bytes()),
        OutputError::Failed(Status::Exited(2))
    );
    assert_eq!(
        refused(format, Status::Killed, GITLEAKS.as_bytes()),
        OutputError::Failed(Status::Killed)
    );
    assert!(
        refused(format, Status::Exited(0), b"  \n")
            .to_string()
            .contains("printed nothing")
    );
    let reason = refused(format, Status::Exited(0), b"oops\n").to_string();
    assert!(
        reason.starts_with("printed gitleaks-json output that cannot be read:"),
        "{reason}"
    );
}

#[test]
fn a_report_that_is_cut_or_continued_is_refused_never_read_as_fewer_leaks() {
    for cut in [
        GITLEAKS.get(..GITLEAKS.len() / 2).unwrap(),
        GITLEAKS.trim_end().strip_suffix(']').unwrap(),
    ] {
        leaks_malformed(cut);
    }
    leaks_malformed(&format!("{GITLEAKS}\n[]"));
    leaks_malformed(&format!("{GITLEAKS} trailing"));
    leaks_malformed("{\"RuleID\": \"x\"}");
    leaks_malformed("null");
}

#[test]
fn a_leak_without_its_rule_file_or_line_is_refused() {
    for report in [
        r#"[{"File": "a.txt", "StartLine": 1}]"#,
        r#"[{"RuleID": "r", "StartLine": 1}]"#,
        r#"[{"RuleID": "r", "File": "a.txt"}]"#,
        r#"[{"RuleID": "r", "File": "a.txt", "StartLine": 0}]"#,
        r#"[{"RuleID": "r", "File": "a.txt", "StartLine": -1}]"#,
        r#"[{"RuleID": "  ", "File": "a.txt", "StartLine": 1}]"#,
        r#"[{"RuleID": "Upper-Case", "File": "a.txt", "StartLine": 1}]"#,
        r#"[{"RuleID": "under_score", "File": "a.txt", "StartLine": 1}]"#,
        r#"[{"RuleID": "-leading", "File": "a.txt", "StartLine": 1}]"#,
        r#"[{"RuleID": "double--dash", "File": "a.txt", "StartLine": 1}]"#,
        r#"[{"RuleID": "has space", "File": "a.txt", "StartLine": 1}]"#,
        r#"[{"RuleID": "r", "File": "", "StartLine": 1}]"#,
    ] {
        leaks_malformed(report);
    }
}

#[test]
fn a_rule_id_longer_than_a_rule_name_is_refused_and_every_rule_of_the_capture_is_read() {
    let long = "a".repeat(65);
    leaks_malformed(&format!(
        r#"[{{"RuleID": "{long}", "File": "a.txt", "StartLine": 1}}]"#
    ));
    let longest = "a".repeat(64);
    let report = format!(r#"[{{"RuleID": "{longest}", "File": "a.txt", "StartLine": 1}}]"#);
    assert_eq!(leaks_ok(Status::Exited(1), &report).diagnostics.len(), 1);
    for id in [
        "1password-service-account-token",
        "aws-access-token",
        "github-pat",
    ] {
        let report = format!(r#"[{{"RuleID": "{id}", "File": "a.txt", "StartLine": 1}}]"#);
        assert_eq!(
            leaks_ok(Status::Exited(1), &report).diagnostics.len(),
            1,
            "{id}"
        );
    }
}

#[test]
fn a_path_that_leaves_the_root_is_refused() {
    for file in [
        "/etc/passwd",
        "../outside.txt",
        "a/../../b",
        "a\\\\b",
        "C:/x",
    ] {
        let report = format!(r#"[{{"RuleID": "r", "File": "{file}", "StartLine": 1}}]"#);
        leaks_malformed(&report);
    }
}

#[test]
fn the_value_fields_are_never_read() {
    // `Secret` and `Match` are not read at all: whatever they hold, even what could not be a
    // string, the report reads the same, so no code after the reader can hold their content.
    let plain = leaks_ok(Status::Exited(1), &unredacted_report("v"));
    for value in [
        "1234",
        "null",
        "{\"nested\": [1, 2, {\"deeper\": true}]}",
        "[\"a\", \"b\"]",
        "\"a string that is not the value\"",
    ] {
        let report = format!(
            "[{{\"RuleID\": \"generic-test-rule\", \"StartLine\": 4, \"File\": \"src/app.txt\", \
             \"Match\": {value}, \"Secret\": {value}}}]"
        );
        assert_eq!(
            leaks_ok(Status::Exited(1), &report).diagnostics.len(),
            1,
            "{value}"
        );
    }
    assert_eq!(plain.diagnostics.len(), 1);
}

#[test]
fn what_is_read_never_holds_the_value_whatever_the_scanner_prints() {
    let value = planted();
    let findings = leaks_ok(Status::Exited(1), &unredacted_report(&value));
    let shown = format!("{findings:?}");
    assert!(!shown.contains(&value), "{shown}");
    let diagnostic = findings.diagnostics.first().unwrap();
    for text in [&diagnostic.rule, &diagnostic.message, &diagnostic.provider] {
        assert!(!text.contains(&value), "{text}");
    }
    // The message is Codebase's own sentence: it holds the rule and nothing the scanner wrote.
    assert_eq!(
        diagnostic.message,
        "a secret was found by the rule `generic-test-rule`"
    );
}

#[test]
fn a_refusal_never_repeats_what_the_scanner_printed() {
    // Each of these reports is refused, and its value sits in a field the reader does read, or
    // in the syntax error itself: the reason names where, never what.
    let value = planted();
    let reports = [
        format!("[{{\"RuleID\": \"r\", \"File\": \"a.txt\", \"StartLine\": \"{value}\"}}]"),
        format!("[{{\"RuleID\": \"r\", \"File\": \"a.txt\", \"StartLine\": 1, \"x\": {value}}}]"),
        format!("[{{\"RuleID\": \"{value} x\", \"File\": \"a.txt\", \"StartLine\": 1}}]"),
        format!("[{{\"RuleID\": \"r\", \"File\": \"/{value}\", \"StartLine\": 1}}]"),
        format!("[{{\"RuleID\": \"r\", \"File\": \"../{value}\", \"StartLine\": 1}}]"),
        format!("[{{\"RuleID\": \"r\", \"File\": \"a.txt\", \"StartLine\": 1}}] {value}"),
        format!("not json {value}"),
        format!("[{{\"RuleID\": 5, \"File\": \"{value}\", \"StartLine\": 1}}]"),
        format!("[{{\"RuleID\": \"r\", \"File\": 7, \"StartLine\": 1, \"Secret\": \"{value}\"}}]"),
    ];
    for report in &reports {
        let reason = leaks_malformed(report);
        assert!(!reason.contains(&value), "{reason}");
        let shown = refused(
            OutputFormat::GitleaksJson,
            Status::Exited(1),
            report.as_bytes(),
        )
        .to_string();
        assert!(!shown.contains(&value), "{shown}");
    }
}

#[test]
fn the_same_leak_reported_twice_stays_two_findings() {
    // The reader reads; it does not decide that a repeat is a repeat.
    let report = r#"[{"RuleID": "r", "File": "a.txt", "StartLine": 3}, {"RuleID": "r", "File": "a.txt", "StartLine": 3}]"#;
    assert_eq!(leaks_ok(Status::Exited(1), report).diagnostics.len(), 2);
}

// The same dialect, for the scopes that have commits: a leak of a range or of the history names
// its commit, and nothing else of the commit (its author, its message, its date) is read.

/// Captured with gitleaks 8.30.1 (`gitleaks git --redact=100 --report-format=json
/// --report-path=- --log-opts=--all <git directory>`) on a repository of five commits, three of
/// which add a synthetic secret; the author and the message are synthetic too.
const GITLEAKS_HISTORY: &str =
    include_str!("../../tests/fixtures/gitleaks-json/history-8.30.1.json");

fn a_commit() -> String {
    ["0123456789", "abcdef0123", "456789abcd", "ef01234567"].concat()
}

fn report_with_commit(commit: &str) -> String {
    format!(
        r#"[{{"RuleID": "github-pat", "File": "a.txt", "StartLine": 1, "Commit": "{commit}"}}]"#
    )
}

#[test]
fn a_leak_of_the_history_names_its_commit_in_codebase_s_own_sentence() {
    let findings = leaks_ok(Status::Exited(1), GITLEAKS_HISTORY);
    let seen: Vec<(&str, &str)> = findings
        .diagnostics
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.location.as_ref().unwrap().path.as_str(),
                diagnostic.message.as_str(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (
                "t.txt",
                "a secret was found by the rule `github-pat` in the commit \
                 `7a25887d71baf4b913855686b16cc1e48dc34006`"
            ),
            (
                "s.txt",
                "a secret was found by the rule `github-pat` in the commit \
                 `dab2fce0e1079e97e7eef811bfa5e3f86dc16b0f`"
            ),
            (
                "old.txt",
                "a secret was found by the rule `github-pat` in the commit \
                 `54c82ca7fcff5851e11f286d4386d65dc17f6b47`"
            ),
        ]
    );
    // The author, the e-mail and the message of the commit are in the capture and not read.
    let shown = format!("{findings:?}");
    for not_read in ["add-t", "a@b.c"] {
        assert!(!shown.contains(not_read), "{shown}");
    }
}

#[test]
fn a_leak_with_no_commit_keeps_the_sentence_of_the_staged_scope() {
    // An empty `Commit` is what gitleaks prints for the staged files.
    let report = report_with_commit("");
    let findings = leaks_ok(Status::Exited(1), &report);
    assert_eq!(
        findings.diagnostics.first().unwrap().message,
        "a secret was found by the rule `github-pat`"
    );
    let findings = leaks_ok(Status::Exited(1), GITLEAKS);
    assert!(
        findings
            .diagnostics
            .iter()
            .all(|diagnostic| !diagnostic.message.contains("commit"))
    );
}

#[test]
fn a_commit_is_an_object_id_in_lower_case_hex_of_40_or_64_digits_and_nothing_else() {
    let sha1 = a_commit();
    assert_eq!(sha1.len(), 40);
    let sha256 = [sha1.as_str(), &sha1[..24]].concat();
    assert_eq!(sha256.len(), 64);
    for commit in [&sha1, &sha256] {
        let findings = leaks_ok(Status::Exited(1), &report_with_commit(commit));
        assert!(
            findings
                .diagnostics
                .first()
                .unwrap()
                .message
                .ends_with(&format!("in the commit `{commit}`"))
        );
    }
    for commit in [
        "abc1234",
        &sha1[..39],
        &format!("{sha1}0"),
        &sha1.to_uppercase(),
        &format!("{}g", &sha1[..39]),
        &format!(" {}", &sha1[1..]),
        "HEAD",
        "main",
        "--output=x",
    ] {
        leaks_malformed(&report_with_commit(commit));
    }
}

#[test]
fn a_commit_field_that_holds_the_value_is_refused_without_repeating_it() {
    let value = planted();
    for commit in [value.clone(), format!("{}{value}", a_commit())] {
        let report = report_with_commit(&commit);
        let reason = leaks_malformed(&report);
        assert!(!reason.contains(&value), "{reason}");
        let shown = refused(
            OutputFormat::GitleaksJson,
            Status::Exited(1),
            report.as_bytes(),
        )
        .to_string();
        assert!(!shown.contains(&value), "{shown}");
    }
    // A commit that is not a string is refused as well, and nothing is echoed.
    leaks_malformed(r#"[{"RuleID": "r", "File": "a.txt", "StartLine": 1, "Commit": 5}]"#);
    // The fields that copy the commit's text are still not read: whatever they hold.
    let report = format!(
        r#"[{{"RuleID": "r", "File": "a.txt", "StartLine": 1, "Commit": "{}", "Message": "{value}", "Author": "{value}", "Email": "{value}", "Fingerprint": "{value}"}}]"#,
        a_commit()
    );
    let shown = format!("{:?}", leaks_ok(Status::Exited(1), &report));
    assert!(!shown.contains(&value), "{shown}");
}
