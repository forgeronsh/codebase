use std::ffi::OsString;
use std::path::Path;

use codebase_core::output::{Status, commitlint};

use super::{
    CONFIG, CONFIG_FILE, FORMATTER, FORMATTER_FILE, Finding, Level, NoVerdict, Verdict, arguments,
    verdict,
};

const REFUSED: &str = r#"{"valid":false,"errorCount":2,"warningCount":0,"results":[{"valid":false,"errors":[{"level":2,"valid":false,"name":"type-case","message":"type must be lower-case"},{"level":2,"valid":false,"name":"type-enum","message":"type must be one of [feat, fix]"}],"warnings":[],"input":"Feat: add parser"}]}
"#;

const WARNED: &str = r#"{"valid":true,"errorCount":0,"warningCount":1,"results":[{"valid":true,"errors":[],"warnings":[{"level":1,"valid":false,"name":"body-leading-blank","message":"body must have leading blank line"}],"input":"feat: x\nbody"}]}
"#;

const CLEAN: &str = r#"{"valid":true,"errorCount":0,"warningCount":0,"results":[{"valid":true,"errors":[],"warnings":[],"input":"feat: x"}]}
"#;

#[test]
fn the_command_line_names_the_configuration_the_formatter_and_the_message() {
    let args = arguments(
        Path::new("/run/c/commitlint.config.cjs"),
        Path::new("/run/c/formatter.mjs"),
        Path::new("/repo/.git/COMMIT_EDITMSG"),
    );
    let expected: Vec<OsString> = [
        "--config=/run/c/commitlint.config.cjs",
        "--format=/run/c/formatter.mjs",
        "--edit=/repo/.git/COMMIT_EDITMSG",
    ]
    .map(OsString::from)
    .to_vec();
    assert_eq!(args, expected);
}

#[test]
fn a_path_that_looks_like_an_option_stays_the_value_of_its_option() {
    let args = arguments(Path::new("c"), Path::new("f"), Path::new("--strict"));
    assert!(args.contains(&OsString::from("--edit=--strict")));
    assert!(args.iter().all(|arg| arg.to_string_lossy().contains('=')));
}

#[test]
fn the_command_line_gives_no_way_for_the_repository_to_change_the_rules() {
    let args = arguments(Path::new("c"), Path::new("f"), Path::new("m"));
    for arg in &args {
        let arg = arg.to_string_lossy();
        for forbidden in [
            "--extends",
            "--parser-preset",
            "--options",
            "--default-config",
            "--strict",
            "--quiet",
            "--env",
            "--from",
            "--to",
            "--last",
        ] {
            assert!(!arg.starts_with(forbidden), "{arg}");
        }
    }
    assert!(
        args.iter()
            .any(|arg| arg.to_string_lossy().starts_with("--config="))
    );
}

#[test]
fn the_files_given_to_commitlint_are_config_conventional_and_a_json_formatter() {
    assert_eq!(CONFIG_FILE, "commitlint.config.cjs");
    assert_eq!(FORMATTER_FILE, "formatter.mjs");
    assert!(CONFIG.contains("@commitlint/config-conventional"));
    // Nothing but config-conventional: no rule of Codebase's own.
    assert!(!CONFIG.contains("rules"));
    assert!(FORMATTER.contains("JSON.stringify(report)"));
}

#[test]
fn a_message_with_an_error_is_refused_with_the_rule_and_the_text() {
    let Ok(Verdict::Refused { findings, message }) = verdict(Status::Exited(1), REFUSED.as_bytes())
    else {
        panic!("refused");
    };
    assert_eq!(message, "Feat: add parser");
    assert_eq!(
        findings,
        vec![
            Finding {
                level: Level::Error,
                rule: "type-case".to_owned(),
                message: "type must be lower-case".to_owned()
            },
            Finding {
                level: Level::Error,
                rule: "type-enum".to_owned(),
                message: "type must be one of [feat, fix]".to_owned()
            },
        ]
    );
}

#[test]
fn a_message_with_warnings_only_is_accepted() {
    let Ok(Verdict::Accepted { warnings }) = verdict(Status::Exited(0), WARNED.as_bytes()) else {
        panic!("accepted");
    };
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings.first().map(|w| w.level), Some(Level::Warning));
    assert!(
        verdict(Status::Exited(0), CLEAN.as_bytes())
            .unwrap()
            .is_accepted()
    );
}

#[test]
fn an_empty_message_gets_no_verdict_because_commitlint_lints_nothing() {
    let nothing = r#"{"valid":true,"errorCount":0,"warningCount":0,"results":[]}"#;
    assert_eq!(
        verdict(Status::Exited(0), nothing.as_bytes()),
        Err(NoVerdict::NothingLinted)
    );
}

#[test]
fn a_report_of_more_than_one_message_is_no_verdict() {
    let two = format!(
        "{{\"valid\":true,\"errorCount\":0,\"warningCount\":0,\"results\":[{r},{r}]}}",
        r = r#"{"valid":true,"errors":[],"warnings":[],"input":"feat: x"}"#
    );
    assert_eq!(
        verdict(Status::Exited(0), two.as_bytes()),
        Err(NoVerdict::TooMany(2))
    );
}

#[test]
fn what_cannot_be_read_is_no_verdict_and_never_an_acceptance() {
    for (status, stdout) in [
        (Status::Exited(0), ""),
        (Status::Exited(1), ""),
        (Status::Exited(9), CLEAN),
        (Status::Exited(2), CLEAN),
        (Status::Killed, CLEAN),
        (Status::Exited(0), "not json"),
        (Status::Exited(0), &CLEAN[..CLEAN.len() / 2]),
        // Exit code 0 over a report of errors, and exit code 1 over a clean report.
        (Status::Exited(0), REFUSED),
        (Status::Exited(1), CLEAN),
    ] {
        let result = verdict(status, stdout.as_bytes());
        assert!(
            matches!(result, Err(NoVerdict::Output(_))),
            "{status:?} {stdout:?}: {result:?}"
        );
    }
}

#[test]
fn the_reader_error_is_kept_whole_in_the_no_verdict() {
    let Err(NoVerdict::Output(error)) = verdict(Status::Exited(9), b"") else {
        panic!("no verdict");
    };
    assert_eq!(error, commitlint::Error::Failed(Status::Exited(9)));
}

#[test]
fn the_report_of_a_refusal_names_each_rule_and_shows_the_message() {
    let verdict = verdict(Status::Exited(1), REFUSED.as_bytes()).unwrap();
    assert_eq!(
        verdict.report(),
        "codebase: commit message refused by commitlint (2 errors)\n\
         \x20 error type-case: type must be lower-case\n\
         \x20 error type-enum: type must be one of [feat, fix]\n\
         the message:\n\
         \x20 Feat: add parser\n"
    );
}

#[test]
fn the_report_of_an_acceptance_lists_its_warnings_and_says_nothing_otherwise() {
    let warned = verdict(Status::Exited(0), WARNED.as_bytes()).unwrap();
    assert_eq!(
        warned.report(),
        "codebase: commit message accepted by commitlint (1 warning)\n\
         \x20 warning body-leading-blank: body must have leading blank line\n"
    );
    let clean = verdict(Status::Exited(0), CLEAN.as_bytes()).unwrap();
    assert_eq!(clean.report(), "");
}

#[test]
fn the_report_cannot_drive_the_terminal_with_what_commitlint_or_the_message_holds() {
    let stdout = REFUSED
        .replace(
            "Feat: add parser",
            "Feat: \\u001b[2Jadd\\u0007 parser\\n\\u001b]0;x",
        )
        .replace("must be lower-case", "must \\u001b[31m be");
    let report = verdict(Status::Exited(1), stdout.as_bytes())
        .unwrap()
        .report();
    assert!(!report.contains('\u{1b}'));
    assert!(!report.contains('\u{7}'));
    // Lines of the message stay lines of the message, each indented.
    assert!(report.contains("  Feat: \u{fffd}[2Jadd\u{fffd} parser\n  \u{fffd}]0;x\n"));
}
