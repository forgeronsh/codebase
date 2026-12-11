//! The commit message corpus: its shape, and that its verdicts are commitlint's own.
//!
//! The fixture is recorded once by `tests/fixtures/record.mjs` and read here as data: no Node, no
//! network. The adapter's mapping (CB-85) is tested against the raw output kept beside each verdict.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

use serde_json::Value;

const CORPUS: &str = include_str!("fixtures/commit-corpus.json");

fn corpus() -> Value {
    serde_json::from_str(CORPUS).expect("the corpus is valid JSON")
}

fn cases<'a>(corpus: &'a Value, set: &str) -> &'a Vec<Value> {
    corpus[set]
        .as_array()
        .unwrap_or_else(|| panic!("`{set}` is a list"))
}

fn find<'a>(corpus: &'a Value, message: &str) -> &'a Value {
    cases(corpus, "hand")
        .iter()
        .find(|case| case["message"] == message)
        .unwrap_or_else(|| panic!("no hand case for {message:?}"))
}

fn valid(case: &Value) -> bool {
    case["verdict"]["valid"]
        .as_bool()
        .expect("verdict.valid is a boolean")
}

fn rule_names(case: &Value, list: &str) -> Vec<String> {
    case["verdict"][list]
        .as_array()
        .unwrap_or_else(|| panic!("verdict.{list} is a list"))
        .iter()
        .map(|name| name.as_str().expect("a rule name").to_owned())
        .collect()
}

#[test]
fn the_file_says_what_recorded_it() {
    let recorded = &corpus()["recorded"];
    assert_eq!(recorded["commitlint"], "21.3.0");
    assert_eq!(recorded["config-conventional"], "21.3.0");
    assert!(
        recorded["command"]
            .as_str()
            .is_some_and(|c| c.contains("record.mjs"))
    );
    assert!(
        recorded["install"]
            .as_str()
            .is_some_and(|c| c.contains("@commitlint/lint@21.3.0"))
    );
    assert!(
        recorded["node"]
            .as_str()
            .is_some_and(|v| v.starts_with('v'))
    );
    assert!(recorded["date"].as_str().is_some_and(|d| d.len() == 10));
}

#[test]
fn the_hand_cases_are_at_least_32_and_distinct() {
    let corpus = corpus();
    let hand = cases(&corpus, "hand");
    assert!(hand.len() >= 32, "{} hand cases", hand.len());
    let mut messages: Vec<&str> = hand.iter().filter_map(|c| c["message"].as_str()).collect();
    messages.sort_unstable();
    messages.dedup();
    assert_eq!(messages.len(), hand.len(), "a message appears twice");
    assert!(
        hand.iter()
            .all(|c| c["name"].as_str().is_some_and(|n| !n.is_empty()))
    );
}

#[test]
fn the_hand_cases_cover_what_the_ticket_names() {
    let corpus = corpus();
    for message in [
        "feat(): x",
        "revert : x",
        "Merge branch 'main' into topic",
        "fixup! feat: add parser",
        "Feat: add parser",
        "feat:add parser",
        "feat: x\nbody without a blank line",
    ] {
        find(&corpus, message);
    }
    // A header over the length limit: one case at 100 characters, one at 101.
    let lengths: Vec<usize> = cases(&corpus, "hand")
        .iter()
        .filter_map(|c| c["message"].as_str())
        .filter(|m| m.starts_with("feat: a") && !m.contains('\n'))
        .map(|m| m.chars().count())
        .collect();
    assert!(
        lengths.contains(&100) && lengths.contains(&101),
        "header lengths {lengths:?}"
    );
}

#[test]
fn the_combinatorial_set_is_at_least_940_distinct_messages() {
    let corpus = corpus();
    let set = cases(&corpus, "combinatorial");
    assert!(set.len() >= 940, "{} combinatorial messages", set.len());
    let mut messages: Vec<&str> = set.iter().filter_map(|c| c["message"].as_str()).collect();
    messages.sort_unstable();
    messages.dedup();
    assert_eq!(messages.len(), set.len(), "a message appears twice");
}

#[test]
fn every_message_has_commitlints_verdict_and_raw_output() {
    let corpus = corpus();
    for set in ["hand", "combinatorial"] {
        for case in cases(&corpus, set) {
            let message = case["message"].as_str().expect("a message");
            let raw = &case["raw"];
            // commitlint trims the message it reports as `input`.
            let input = raw["input"].as_str().expect("raw.input");
            assert_eq!(
                input.trim(),
                message.trim(),
                "raw output is of another message"
            );
            for list in ["errors", "warnings"] {
                let raw_names: Vec<&str> = raw[list]
                    .as_array()
                    .unwrap_or_else(|| panic!("raw.{list} of {message:?}"))
                    .iter()
                    .filter_map(|r| r["name"].as_str())
                    .collect();
                assert_eq!(raw_names, rule_names(case, list), "{list} of {message:?}");
            }
            assert_eq!(
                raw["valid"], case["verdict"]["valid"],
                "valid of {message:?}"
            );
            assert_eq!(
                valid(case),
                rule_names(case, "errors").is_empty(),
                "{message:?}"
            );
        }
    }
}

#[test]
fn the_two_cases_a_home_made_checker_got_wrong_are_commitlints_verdicts() {
    let corpus = corpus();
    // Spike 04 section 3.2: commitlint accepts `feat():` and ignores `revert : x`.
    assert!(valid(find(&corpus, "feat(): x")));
    assert!(valid(find(&corpus, "revert : x")));
}

#[test]
fn commitlints_verdicts_on_the_hand_cases() {
    let corpus = corpus();
    assert!(valid(find(&corpus, "feat: add parser")));
    // Merge and fixup! are ignored by default.
    assert!(valid(find(&corpus, "Merge branch 'main' into topic")));
    assert!(valid(find(&corpus, "fixup! feat: add parser")));
    assert!(rule_names(find(&corpus, "Feat: add parser"), "errors").contains(&"type-case".into()));
    assert!(
        rule_names(find(&corpus, "feat:add parser"), "errors").contains(&"subject-empty".into())
    );
    // config-conventional only warns about a missing blank line before the body: valid, exit 0.
    let no_blank = find(&corpus, "feat: x\nbody without a blank line");
    assert!(valid(no_blank));
    assert!(rule_names(no_blank, "warnings").contains(&"body-leading-blank".into()));
    // The header limit is 100: 100 characters pass, 101 fail.
    let over = cases(&corpus, "hand")
        .iter()
        .find(|c| {
            c["message"]
                .as_str()
                .is_some_and(|m| m.chars().count() == 101 && m.starts_with("feat: a"))
        })
        .expect("a 101-character header");
    assert!(rule_names(over, "errors").contains(&"header-max-length".into()));
}

#[test]
fn the_combinatorial_set_has_both_verdicts() {
    let corpus = corpus();
    let set = cases(&corpus, "combinatorial");
    let valid_count = set.iter().filter(|c| valid(c)).count();
    assert!(
        valid_count > 0 && valid_count < set.len(),
        "{valid_count} valid of {}",
        set.len()
    );
}
