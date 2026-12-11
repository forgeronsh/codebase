//! The reader of `commitlint-json`, on what commitlint 21.3.0 printed (recorded by
//! `crates/conventional/tests/fixtures/record-cli.mjs`), and on that output altered one
//! way at a time.

use super::{Error, Linted, Rule, read};
use crate::output::Status;

/// `feat: add parser`, exit code 0.
const VALID: &str = r#"{"valid":true,"errorCount":0,"warningCount":0,"results":[{"valid":true,"errors":[],"warnings":[],"input":"feat: add parser"}]}
"#;

/// `Feat: add parser`, exit code 1.
const ERRORS: &str = r#"{"valid":false,"errorCount":2,"warningCount":0,"results":[{"valid":false,"errors":[{"level":2,"valid":false,"name":"type-case","message":"type must be lower-case"},{"level":2,"valid":false,"name":"type-enum","message":"type must be one of [build, chore, ci, docs, feat, fix, perf, refactor, revert, style, test]"}],"warnings":[],"input":"Feat: add parser"}]}
"#;

/// `feat: x` and a body with no blank line before it, exit code 0.
const WARNING: &str = r#"{"valid":true,"errorCount":0,"warningCount":1,"results":[{"valid":true,"errors":[],"warnings":[{"level":1,"valid":false,"name":"body-leading-blank","message":"body must have leading blank line"}],"input":"feat: x\nbody without a blank line"}]}
"#;

/// An empty message, exit code 0: commitlint linted nothing.
const NOTHING_LINTED: &str = r#"{"valid":true,"errorCount":0,"warningCount":0,"results":[]}
"#;

/// A configuration with no rules, exit code 9.
const NO_RULES: &str = r#"{"valid":false,"errorCount":1,"warningCount":0,"results":[{"valid":false,"errors":[{"level":2,"valid":false,"name":"empty-rules","message":"Please add rules to your `commitlint.config.js`"}],"warnings":[],"input":"feat: add parser"}]}
"#;

fn exited(code: i32) -> Status {
    Status::Exited(code)
}

fn rule(name: &str, message: &str) -> Rule {
    Rule {
        name: name.to_owned(),
        message: message.to_owned(),
    }
}

#[test]
fn a_valid_message_reads_as_a_result_with_nothing_to_say() {
    let report = read(exited(0), VALID.as_bytes()).unwrap();
    assert_eq!(
        report.results,
        vec![Linted {
            input: "feat: add parser".to_owned(),
            errors: vec![],
            warnings: vec![],
        }]
    );
}

#[test]
fn the_rules_that_failed_are_read_with_their_names_and_messages_in_order() {
    let report = read(exited(1), ERRORS.as_bytes()).unwrap();
    let [linted] = report.results.as_slice() else {
        panic!("one result");
    };
    assert_eq!(linted.input, "Feat: add parser");
    assert_eq!(
        linted.errors,
        vec![
            rule("type-case", "type must be lower-case"),
            rule(
                "type-enum",
                "type must be one of [build, chore, ci, docs, feat, fix, perf, refactor, revert, style, test]"
            ),
        ]
    );
    assert!(linted.warnings.is_empty());
}

#[test]
fn a_warning_is_read_and_does_not_make_an_error() {
    let report = read(exited(0), WARNING.as_bytes()).unwrap();
    let [linted] = report.results.as_slice() else {
        panic!("one result");
    };
    assert!(linted.errors.is_empty());
    assert_eq!(
        linted.warnings,
        vec![rule(
            "body-leading-blank",
            "body must have leading blank line"
        )]
    );
}

#[test]
fn a_report_with_no_result_is_read_as_such_and_not_as_a_valid_message() {
    let report = read(exited(0), NOTHING_LINTED.as_bytes()).unwrap();
    assert!(report.results.is_empty());
}

#[test]
fn only_exit_codes_0_and_1_mean_commitlint_ran_to_the_end() {
    // 9 is what commitlint gives a configuration with no rules, and it still prints a report.
    assert_eq!(
        read(exited(9), NO_RULES.as_bytes()),
        Err(Error::Failed(exited(9)))
    );
    // 2 and 3 are `--strict`, which Codebase never passes.
    for code in [2, 3, 127, -1] {
        assert_eq!(
            read(exited(code), ERRORS.as_bytes()),
            Err(Error::Failed(exited(code))),
            "exit code {code}"
        );
    }
    assert_eq!(
        read(Status::Killed, VALID.as_bytes()),
        Err(Error::Failed(Status::Killed))
    );
}

#[test]
fn exit_code_1_with_nothing_on_stdout_is_no_report() {
    // What commitlint does when it cannot find its configuration, its formatter or the file.
    assert_eq!(read(exited(1), b""), Err(Error::Empty));
    assert_eq!(read(exited(1), b" \n"), Err(Error::Empty));
    assert_eq!(read(exited(0), b""), Err(Error::Empty));
}

#[test]
fn output_that_is_not_utf_8_is_refused() {
    let mut bytes = VALID.as_bytes().to_vec();
    bytes.insert(10, 0xff);
    assert_eq!(read(exited(0), &bytes), Err(Error::NotUtf8 { offset: 10 }));
}

#[test]
fn output_that_is_not_the_report_is_refused() {
    for text in [
        "All good.\n",
        "{",
        "[]",
        "null",
        // Cut short.
        &VALID[..VALID.len() / 2],
        // Anything before or after the document.
        &format!("warning\n{VALID}"),
        &format!("{VALID}{VALID}"),
        &format!("{VALID}done\n"),
    ] {
        assert!(
            matches!(read(exited(0), text.as_bytes()), Err(Error::Malformed(_))),
            "{text:?}"
        );
    }
}

#[test]
fn a_key_more_or_less_than_the_pinned_version_prints_is_refused() {
    let with_extra_key = VALID.replace("\"input\"", "\"fixed\":\"x\",\"input\"");
    let with_extra_top_key = VALID.replace("{\"valid\"", "{\"extra\":1,\"valid\"");
    let without_input = VALID.replace(",\"input\":\"feat: add parser\"", "");
    let without_counts = VALID.replace("\"errorCount\":0,", "");
    let extra_rule_key = ERRORS.replace("\"level\":2,", "\"level\":2,\"fix\":true,");
    for text in [
        with_extra_key,
        with_extra_top_key,
        without_input,
        without_counts,
        extra_rule_key,
    ] {
        let status = if text.contains("type-case") { 1 } else { 0 };
        assert!(
            matches!(
                read(exited(status), text.as_bytes()),
                Err(Error::Malformed(_))
            ),
            "{text}"
        );
    }
}

#[test]
fn a_report_that_contradicts_itself_is_refused() {
    let cases = [
        // The counts are not the lists.
        ERRORS.replace("\"errorCount\":2", "\"errorCount\":1"),
        WARNING.replace("\"warningCount\":1", "\"warningCount\":0"),
        // `valid` says what the errors do not.
        ERRORS.replace(
            "\"valid\":false,\"errorCount\"",
            "\"valid\":true,\"errorCount\"",
        ),
        ERRORS.replacen("\"valid\":false", "\"valid\":true", 2),
        VALID.replace("\"valid\":true", "\"valid\":false"),
        // A level that is not the list's: an error is 2, a warning is 1.
        ERRORS.replace(
            "\"level\":2,\"valid\":false,\"name\":\"type-case\"",
            "\"level\":1,\"valid\":false,\"name\":\"type-case\"",
        ),
        WARNING.replace("\"level\":1", "\"level\":2"),
        WARNING.replace("\"level\":1", "\"level\":0"),
        // A rule listed as failing that says it holds.
        ERRORS.replace(
            "\"level\":2,\"valid\":false,\"name\":\"type-case\"",
            "\"level\":2,\"valid\":true,\"name\":\"type-case\"",
        ),
    ];
    for text in cases {
        let status = if text.contains("type-case") { 1 } else { 0 };
        assert!(
            matches!(
                read(exited(status), text.as_bytes()),
                Err(Error::Contradiction(_))
            ),
            "{text}"
        );
    }
}

#[test]
fn a_report_that_does_not_agree_with_the_exit_code_is_refused() {
    // Errors reported, exit code 0: a valid exit hides what the report holds.
    assert!(matches!(
        read(exited(0), ERRORS.as_bytes()),
        Err(Error::Contradiction(_))
    ));
    // Exit code 1 says commitlint found something, and the report holds no error.
    assert!(matches!(
        read(exited(1), VALID.as_bytes()),
        Err(Error::Contradiction(_))
    ));
    assert!(matches!(
        read(exited(1), WARNING.as_bytes()),
        Err(Error::Contradiction(_))
    ));
    assert!(matches!(
        read(exited(1), NOTHING_LINTED.as_bytes()),
        Err(Error::Contradiction(_))
    ));
}

#[test]
fn control_characters_in_what_commitlint_says_are_kept_for_the_caller_to_neutralise() {
    let text = VALID.replace("feat: add parser", "feat: \\u001b[2Jx");
    let report = read(exited(0), text.as_bytes()).unwrap();
    assert_eq!(
        report.results.first().map(|linted| linted.input.as_str()),
        Some("feat: \u{1b}[2Jx")
    );
}
