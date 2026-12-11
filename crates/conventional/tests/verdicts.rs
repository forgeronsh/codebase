//! The mapping of commitlint's output into a verdict, on the fixtures of CB-83 and CB-85:
//!
//! - `commit-corpus.json`: for each of the 1005 messages, the report commitlint's Node API gave
//!   (`raw`) and the verdict reduced from it. The mapping is run on that report in the envelope
//!   the command line prints it in.
//! - `commitlint-cli.json`: for the same messages, what the commitlint command line printed,
//!   with the configuration and the formatter Codebase gives it, and its exit code; and runs that
//!   went wrong.
//!
//! No Node and no network: both files were recorded once, by hand (`record.mjs`,
//! `record-cli.mjs`). A disagreement is listed by message, and the test fails on any.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

use codebase_conventional::{Finding, Level, NoVerdict, Verdict, verdict};
use codebase_core::output::Status;
use serde_json::{Value, json};

const CORPUS: &str = include_str!("fixtures/commit-corpus.json");
const CLI: &str = include_str!("fixtures/commitlint-cli.json");

fn corpus() -> Value {
    serde_json::from_str(CORPUS).unwrap()
}

fn cli() -> Value {
    serde_json::from_str(CLI).unwrap()
}

/// Every message of the corpus, the hand cases then the combinatorial set.
fn cases(corpus: &Value) -> Vec<&Value> {
    ["hand", "combinatorial"]
        .into_iter()
        .flat_map(|set| corpus[set].as_array().unwrap())
        .collect()
}

/// What the command line prints for one result: the report of the Node API, in its envelope.
fn envelope(raw: &Value) -> String {
    let errors = raw["errors"].as_array().unwrap().len();
    let warnings = raw["warnings"].as_array().unwrap().len();
    json!({
        "valid": raw["valid"],
        "errorCount": errors,
        "warningCount": warnings,
        "results": [raw],
    })
    .to_string()
}

fn exit_of(valid: bool) -> Status {
    Status::Exited(i32::from(!valid))
}

/// The rule names a verdict carries, errors first, then warnings.
fn rules(verdict: &Verdict) -> (Vec<String>, Vec<String>) {
    let (findings, warnings) = match verdict {
        Verdict::Accepted { warnings } => (Vec::new(), warnings.clone()),
        Verdict::Refused { findings, .. } => (
            findings
                .iter()
                .filter(|f| f.level == Level::Error)
                .cloned()
                .collect::<Vec<Finding>>(),
            findings
                .iter()
                .filter(|f| f.level == Level::Warning)
                .cloned()
                .collect(),
        ),
    };
    let rule = |list: Vec<Finding>| list.into_iter().map(|f| f.rule).collect();
    (rule(findings), rule(warnings))
}

/// Compares a verdict with the one recorded; `None` when they agree.
fn disagreement(got: &Verdict, recorded: &Value) -> Option<String> {
    let valid = recorded["valid"].as_bool().unwrap();
    let want = (
        names_of(&recorded["errors"]),
        names_of(&recorded["warnings"]),
    );
    let have = rules(got);
    (got.is_accepted() != valid || have != want).then(|| {
        format!(
            "accepted {}, recorded valid {valid}; rules {have:?}, recorded {want:?}",
            got.is_accepted()
        )
    })
}

fn names_of(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn on_the_reports_of_the_corpus_the_mapping_gives_the_recorded_verdict_of_every_message() {
    let corpus = corpus();
    let mut disagreements = Vec::new();
    let mut checked = 0;
    for case in cases(&corpus) {
        checked += 1;
        let message = case["message"].as_str().unwrap();
        let stdout = envelope(&case["raw"]);
        match verdict(
            exit_of(case["verdict"]["valid"].as_bool().unwrap()),
            stdout.as_bytes(),
        ) {
            Ok(got) => {
                if let Some(why) = disagreement(&got, &case["verdict"]) {
                    disagreements.push(format!("{message:?}: {why}"));
                }
            }
            Err(error) => disagreements.push(format!("{message:?}: no verdict: {error}")),
        }
    }
    assert!(checked >= 1000, "{checked} messages");
    assert!(
        disagreements.is_empty(),
        "{} of {checked} messages disagree with commitlint:\n{}",
        disagreements.len(),
        disagreements.join("\n")
    );
}

/// The messages commitlint's command line gives no result for, and so the mapping no verdict:
/// an empty message makes it print a report of no result, where the Node API says it is valid.
const NO_RESULT_ON_THE_COMMAND_LINE: [&str; 1] = [""];

#[test]
fn on_what_the_command_line_printed_the_mapping_gives_the_recorded_verdict_of_every_message() {
    let corpus = corpus();
    let cli = cli();
    let runs = cli["runs"].as_array().unwrap();
    let cases = cases(&corpus);
    assert_eq!(runs.len(), cases.len(), "one run per message");
    let mut disagreements = Vec::new();
    let mut no_result = Vec::new();
    for (case, run) in cases.iter().zip(runs) {
        let message = case["message"].as_str().unwrap();
        assert_eq!(
            run["message"].as_str(),
            Some(message),
            "runs follow the corpus"
        );
        let status = Status::Exited(i32::try_from(run["exit"].as_i64().unwrap()).unwrap());
        match verdict(status, run["stdout"].as_str().unwrap().as_bytes()) {
            Ok(got) => {
                if let Some(why) = disagreement(&got, &case["verdict"]) {
                    disagreements.push(format!("{message:?}: {why}"));
                }
            }
            Err(NoVerdict::NothingLinted) => no_result.push(message),
            Err(error) => disagreements.push(format!("{message:?}: no verdict: {error}")),
        }
    }
    assert!(
        disagreements.is_empty(),
        "{} messages disagree with commitlint:\n{}",
        disagreements.len(),
        disagreements.join("\n")
    );
    assert_eq!(no_result, NO_RESULT_ON_THE_COMMAND_LINE);
}

fn recorded_verdict(message: &str) -> Verdict {
    let cli = cli();
    let run = cli["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|run| run["message"] == message)
        .unwrap_or_else(|| panic!("no run for {message:?}"))
        .clone();
    let status = Status::Exited(i32::try_from(run["exit"].as_i64().unwrap()).unwrap());
    verdict(status, run["stdout"].as_str().unwrap().as_bytes()).unwrap()
}

#[test]
fn merge_and_fixup_messages_are_accepted_as_commitlint_does_by_default() {
    for message in [
        "Merge branch 'main' into topic",
        "Merge pull request #1 from a/b",
        "fixup! feat: add parser",
        "squash! fix: x",
        "Revert \"feat: add parser\"",
    ] {
        assert_eq!(
            recorded_verdict(message),
            Verdict::Accepted { warnings: vec![] },
            "{message:?}"
        );
    }
}

#[test]
fn the_two_messages_a_home_made_checker_got_wrong_are_commitlints_verdicts() {
    // Spike 04, section 3.2: commitlint accepts `feat():` and ignores `revert : x`.
    assert!(recorded_verdict("feat(): x").is_accepted());
    assert!(recorded_verdict("revert : x").is_accepted());
}

#[test]
fn a_refusal_on_the_command_line_names_the_rule_and_shows_the_message() {
    let Verdict::Refused { findings, message } = recorded_verdict("Feat: add parser") else {
        panic!("refused");
    };
    assert_eq!(message, "Feat: add parser");
    let rules: Vec<&str> = findings.iter().map(|f| f.rule.as_str()).collect();
    assert_eq!(rules, ["type-case", "type-enum"]);
}

#[test]
fn a_warning_only_message_is_accepted_with_its_warning() {
    let Verdict::Accepted { warnings } = recorded_verdict("feat: x\nbody without a blank line")
    else {
        panic!("accepted");
    };
    assert_eq!(
        warnings.iter().map(|w| w.rule.as_str()).collect::<Vec<_>>(),
        ["body-leading-blank"]
    );
}

#[test]
fn the_runs_that_went_wrong_give_no_verdict() {
    let cli = cli();
    let failures = cli["failures"].as_array().unwrap();
    assert!(failures.len() >= 7, "{} failures recorded", failures.len());
    for run in failures {
        let name = run["name"].as_str().unwrap();
        let status = Status::Exited(i32::try_from(run["exit"].as_i64().unwrap()).unwrap());
        let result = verdict(status, run["stdout"].as_str().unwrap().as_bytes());
        assert!(
            matches!(result, Err(NoVerdict::Output(_))),
            "{name}: {result:?}"
        );
    }
    // Most of them exit with 1, as a refusal does: the exit code alone is not a verdict.
    assert!(failures.iter().filter(|run| run["exit"] == 1).count() >= 6);
}

#[test]
fn no_exit_code_but_the_recorded_one_gives_a_verdict_on_any_recorded_output() {
    let cli = cli();
    for run in cli["runs"].as_array().unwrap() {
        let message = run["message"].as_str().unwrap();
        let recorded = i32::try_from(run["exit"].as_i64().unwrap()).unwrap();
        for code in [0, 1, 2, 3, 9, 126, 127, 255] {
            let result = verdict(
                Status::Exited(code),
                run["stdout"].as_str().unwrap().as_bytes(),
            );
            if code == recorded {
                continue;
            }
            assert!(
                result.is_err(),
                "{message:?} recorded with exit {recorded}, gave a verdict with exit {code}"
            );
        }
        assert!(
            verdict(Status::Killed, run["stdout"].as_str().unwrap().as_bytes()).is_err(),
            "{message:?}"
        );
    }
}

#[test]
fn a_recorded_output_cut_anywhere_is_never_a_verdict() {
    let cli = cli();
    for (index, run) in cli["runs"].as_array().unwrap().iter().enumerate() {
        let stdout = run["stdout"].as_str().unwrap();
        let status = Status::Exited(i32::try_from(run["exit"].as_i64().unwrap()).unwrap());
        // Every cut for the hand cases, every seventh for the rest.
        let step = if index < 45 { 1 } else { 7 };
        // A cut that leaves the whole document, and only drops the line end, is not a cut.
        for cut in (0..stdout.trim_end().len()).step_by(step) {
            let Some(prefix) = stdout.get(..cut) else {
                continue;
            };
            assert!(
                verdict(status, prefix.as_bytes()).is_err(),
                "{:?} cut at {cut}",
                run["message"]
            );
        }
        // Text after the document is no verdict either.
        assert!(verdict(status, format!("{stdout}x").as_bytes()).is_err());
    }
}

#[test]
fn the_recorded_versions_are_the_pinned_ones() {
    let cli = cli();
    assert_eq!(cli["recorded"]["commitlint"], "21.3.0");
    assert_eq!(cli["recorded"]["config-conventional"], "21.3.0");
}
