use std::num::NonZeroU32;

use super::{Findings, OutputError, Status, read};
use crate::adapter::OutputFormat;
use crate::diagnostics::{Diagnostic, Location, Region, Severity};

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
    match read(format, PROVIDER, status, stdout.as_bytes()) {
        Ok(findings) => findings,
        Err(error) => panic!("expected findings, got the error: {error}"),
    }
}

fn refused(format: OutputFormat, status: Status, stdout: &[u8]) -> OutputError {
    match read(format, PROVIDER, status, stdout) {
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
        (OutputFormat::Json, JSON_FINDINGS),
        (OutputFormat::Lines, LINES_FINDINGS),
    ] {
        let findings = ok(format, Status::Exited(1), stdout);
        assert_eq!(findings.diagnostics, expected_findings(), "{format}");
        assert_eq!(findings.files_checked, 3, "{format}");
    }
}

#[test]
fn a_clean_output_reads_as_no_finding() {
    for (format, stdout) in [
        (OutputFormat::Json, JSON_CLEAN),
        (OutputFormat::Lines, LINES_CLEAN),
    ] {
        let findings = ok(format, Status::Exited(0), stdout);
        assert!(findings.diagnostics.is_empty(), "{format}");
        assert_eq!(findings.files_checked, 3, "{format}");
    }
}

#[test]
fn windows_line_endings_read_the_same() {
    let findings = ok(
        OutputFormat::Lines,
        Status::Exited(1),
        &LINES_FINDINGS.replace('\n', "\r\n"),
    );
    assert_eq!(findings.diagnostics, expected_findings());
}

#[test]
fn empty_output_is_never_clean_whatever_the_exit_code() {
    for format in [OutputFormat::Json, OutputFormat::Lines, OutputFormat::Sarif] {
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
        (OutputFormat::Json, JSON_FINDINGS),
        (OutputFormat::Json, JSON_CLEAN),
        (OutputFormat::Lines, LINES_FINDINGS),
        (OutputFormat::Lines, LINES_CLEAN),
    ] {
        for cut in 0..complete.len() {
            let Some(prefix) = complete.get(..cut) else {
                continue;
            };
            let lost = complete.get(cut..).unwrap_or_default();
            if format == OutputFormat::Json && lost.trim().is_empty() {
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
            (OutputFormat::Json, JSON_CLEAN),
            (OutputFormat::Lines, LINES_CLEAN),
        ] {
            let error = refused(format, status, stdout.as_bytes());
            assert_eq!(error, OutputError::Failed(status), "{format}");
        }
    }
}

#[test]
fn exit_code_one_without_a_finding_is_refused() {
    for (format, stdout) in [
        (OutputFormat::Json, JSON_CLEAN),
        (OutputFormat::Lines, LINES_CLEAN),
    ] {
        let error = refused(format, Status::Exited(1), stdout.as_bytes());
        assert_eq!(error, OutputError::FindingsMissing, "{format}");
    }
}

#[test]
fn findings_with_exit_code_zero_are_still_findings() {
    let findings = ok(OutputFormat::Lines, Status::Exited(0), LINES_FINDINGS);
    assert_eq!(findings.diagnostics, expected_findings());
}

#[test]
fn output_that_is_not_utf8_is_refused() {
    let mut stdout = LINES_CLEAN.as_bytes().to_vec();
    stdout.insert(2, 0xff);
    let error = refused(OutputFormat::Lines, Status::Exited(0), &stdout);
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
        malformed(OutputFormat::Json, &stdout);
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
        malformed(OutputFormat::Json, stdout);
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
        let reason = malformed(OutputFormat::Lines, stdout);
        assert!(reason.contains(says), "{stdout:?}: {reason}");
    }
}

/// A message that smuggles a new line and a clean summary is a broken record, never the end of
/// the output.
#[test]
fn a_message_that_forges_a_clean_end_is_refused() {
    let stdout = "finding\ta.txt\t1\t1\t-\terror\tr\tbad\nchecked\t3\t0\n\
                  finding\tb.txt\t1\t1\t-\terror\tr\tm\nchecked\t3\t2\n";
    malformed(OutputFormat::Lines, stdout);
}

#[test]
fn text_inside_a_message_stays_data() {
    let stdout = "finding\ta.txt\t1\t1\t-\terror\tr\t\u{1b}[2J checked\t3\t0 \"}]}\n\
                  checked\t3\t1\n";
    let findings = ok(OutputFormat::Lines, Status::Exited(1), stdout);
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
        malformed(OutputFormat::Lines, &format!("{record}\nchecked\t1\t1\n"));
    }
    for result in [
        r#"{"file": "a.txt", "line": 0, "column": 1, "severity": 2, "ruleId": "r", "message": "m"}"#,
        r#"{"file": "a.txt", "line": 1, "column": 3, "endColumn": 3, "severity": 2, "ruleId": "r", "message": "m"}"#,
    ] {
        malformed(
            OutputFormat::Json,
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
    ] {
        let reason = malformed(
            OutputFormat::Lines,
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
        malformed(OutputFormat::Lines, &format!("{record}\nchecked\t1\t1\n"));
    }
    for severity in [0, 3, -2] {
        malformed(
            OutputFormat::Json,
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
        refused(OutputFormat::Json, Status::Exited(0), b"")
            .to_string()
            .contains("printed nothing")
    );
    let reason = refused(OutputFormat::Lines, Status::Exited(0), b"oops\n").to_string();
    assert!(
        reason.starts_with("printed lines output that cannot be read:"),
        "{reason}"
    );
}
