//! The reader of `rustfmt-diff`: what `rustfmt --check -v` prints, captured from rustfmt 1.8.0
//! (Rust 1.93.0, Linux) on the fixture of `crates/cli/tests/fixtures/format` copied to
//! `/tmp/cb75/repo`, and variations of it. The riskiest invariant is that a file rustfmt would
//! change is never read as formatted, so most tests cut, bend or mix the real output and expect
//! a refusal.

use std::num::NonZeroU32;

use super::{Asked, Findings, OutputError, Status, read};
use crate::adapter::OutputFormat;
use crate::diagnostics::{Location, Region, Severity};

const PROVIDER: &str = "rustfmt";
const ROOT: &str = "/tmp/cb75/repo";

const TWO_FILES: &str = include_str!("../../tests/fixtures/rustfmt-diff/two-files.txt");
const CLEAN: &str = include_str!("../../tests/fixtures/rustfmt-diff/clean.txt");
const SYNTAX_ERROR: &str =
    include_str!("../../tests/fixtures/rustfmt-diff/skipped-syntax-error.txt");
const SKIP_ATTRIBUTE: &str =
    include_str!("../../tests/fixtures/rustfmt-diff/skipped-attribute.txt");
const OTHER_CONFIG: &str =
    include_str!("../../tests/fixtures/rustfmt-diff/module-other-config.txt");
const LEAVES_ROOT: &str = include_str!("../../tests/fixtures/rustfmt-diff/leaves-root.txt");

fn files(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn try_read(
    status: Status,
    stdout: &str,
    root: &str,
    files: &[String],
) -> Result<Findings, OutputError> {
    read(
        OutputFormat::RustfmtDiff,
        PROVIDER,
        status,
        stdout.as_bytes(),
        &Asked { root, files },
    )
}

fn three() -> Vec<String> {
    files(&["src/lib.rs", "src/formatted.rs", "src/unformatted.rs"])
}

fn reason(error: OutputError) -> String {
    match error {
        OutputError::Malformed { format, reason } => {
            assert_eq!(format, OutputFormat::RustfmtDiff);
            reason
        }
        other @ (OutputError::Failed(_)
        | OutputError::FindingsMissing
        | OutputError::Empty
        | OutputError::NotUtf8 { .. }) => panic!("expected malformed output, got: {other}"),
    }
}

fn malformed(stdout: &str, asked: &[String]) -> String {
    match try_read(Status::Exited(1), stdout, ROOT, asked) {
        Ok(findings) => panic!("expected a refusal of {stdout:?}, read {findings:?}"),
        Err(error) => reason(error),
    }
}

/// The output of a run with one hunk, whose header says `line`, and a closing line.
fn one_hunk(path: &str, header_line: u32, body: &[&str]) -> String {
    let mut out = format!("Formatting {ROOT}/{path}\nDiff in {ROOT}/{path}:{header_line}:\n");
    for line in body {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("Spent 0.000 secs in the parsing phase, and 0.000 secs in the formatting phase\n");
    out
}

#[test]
fn a_file_rustfmt_would_change_is_one_finding_however_often_it_is_printed() {
    // The captured run prints the unformatted file three times: twice in its own group, and
    // once more as the child of `lib.rs`, with two hunks each time.
    let asked = three();
    let findings = try_read(Status::Exited(1), TWO_FILES, ROOT, &asked).unwrap();
    assert_eq!(findings.diagnostics.len(), 1, "{findings:?}");
    let finding = &findings.diagnostics[0];
    assert_eq!(finding.provider, PROVIDER);
    assert_eq!(finding.rule, "format");
    assert_eq!(finding.severity, Severity::Error);
    // Two hunks, not the six that three printings of them make.
    assert!(finding.message.contains("2 changes"), "{}", finding.message);
    let location = finding.location.as_ref().unwrap();
    assert_eq!(location.path, "src/unformatted.rs");
    // The first change is on line 1, and no column: rustfmt gives a line, not a position.
    assert_eq!(
        location.region,
        Some(Region::line(NonZeroU32::new(1).unwrap()))
    );
    assert_eq!(findings.files_checked, 3);
}

#[test]
fn a_formatted_file_is_a_clean_result() {
    let asked = files(&["src/formatted.rs"]);
    let findings = try_read(Status::Exited(0), CLEAN, ROOT, &asked).unwrap();
    assert!(findings.diagnostics.is_empty());
    assert_eq!(findings.files_checked, 1);
}

#[test]
fn the_finding_is_on_the_first_changed_line_not_on_the_context_before_it() {
    // The hunk starts at line 15 with three lines of context: the change is on line 18.
    let output = one_hunk(
        "src/a.rs",
        15,
        &[" }", " ", " pub fn greet() {", "-    old", "+    new", " }"],
    );
    let findings = try_read(Status::Exited(1), &output, ROOT, &files(&["src/a.rs"])).unwrap();
    let region = findings.diagnostics[0]
        .location
        .as_ref()
        .and_then(|location| location.region)
        .unwrap();
    assert_eq!(region, Region::line(NonZeroU32::new(18).unwrap()));
}

#[test]
fn a_hunk_that_starts_with_an_insertion_is_placed_on_the_line_it_goes_before() {
    // Two lines of context, then a line added: it goes before line 12.
    let output = one_hunk("src/a.rs", 10, &[" a", " b", "+inserted", " c"]);
    let findings = try_read(Status::Exited(1), &output, ROOT, &files(&["src/a.rs"])).unwrap();
    let region = findings.diagnostics[0]
        .location
        .as_ref()
        .and_then(|location| location.region)
        .unwrap();
    assert_eq!(region, Region::line(NonZeroU32::new(12).unwrap()));
}

#[test]
fn a_file_with_two_hunks_is_placed_on_the_first() {
    // Hunks are printed in file order: the first one places the finding.
    let mut output = format!("Formatting {ROOT}/src/a.rs\n");
    output.push_str(&format!("Diff in {ROOT}/src/a.rs:3:\n-x\n+y\n"));
    output.push_str(&format!("Diff in {ROOT}/src/a.rs:40:\n-p\n+q\n"));
    output.push_str(
        "Spent 0.000 secs in the parsing phase, and 0.000 secs in the formatting phase\n",
    );
    let findings = try_read(Status::Exited(1), &output, ROOT, &files(&["src/a.rs"])).unwrap();
    assert_eq!(findings.diagnostics.len(), 1);
    let region = findings.diagnostics[0]
        .location
        .as_ref()
        .and_then(|location| location.region)
        .unwrap();
    assert_eq!(region, Region::line(NonZeroU32::new(3).unwrap()));
}

#[test]
fn an_output_cut_anywhere_is_refused() {
    // A prefix at the end of a group is the dangerous one: it is whole in its own lines, and a
    // file whose group never came would be read as formatted. So every proper prefix is refused,
    // at a line boundary, at a group boundary and inside a line.
    let asked = three();
    assert!(try_read(Status::Exited(1), TWO_FILES, ROOT, &asked).is_ok());
    for (end, _) in TWO_FILES.char_indices().skip(1) {
        assert!(
            try_read(Status::Exited(1), &TWO_FILES[..end], ROOT, &asked).is_err(),
            "a cut at byte {end} was read as a result:\n{}",
            &TWO_FILES[..end]
        );
    }
}

#[test]
fn a_file_whose_group_never_came_is_not_read_as_formatted_though_a_module_named_it() {
    // Captured: `a.rs` declares `sub/m.rs` as a module, which rustfmt formats in the group of
    // `a.rs` under the root's configuration (no diff) and again, in its own group, under the
    // configuration of its folder (a diff). Cut after the first group, `sub/m.rs` has been named
    // and shows no diff, but its own group, which holds the diff, is missing.
    let asked = files(&["a.rs", "sub/m.rs"]);
    let root = "/tmp/cb75/repo2";
    let whole = try_read(Status::Exited(1), OTHER_CONFIG, root, &asked).unwrap();
    let paths: Vec<&str> = whole
        .diagnostics
        .iter()
        .map(|finding| finding.location.as_ref().unwrap().path.as_str())
        .collect();
    assert_eq!(paths, ["a.rs", "sub/m.rs"]);
    let first_group_end = OTHER_CONFIG.find("Spent").unwrap();
    let first_group_end = first_group_end + OTHER_CONFIG[first_group_end..].find('\n').unwrap() + 1;
    let cut = &OTHER_CONFIG[..first_group_end];
    let message = reason(try_read(Status::Exited(1), cut, root, &asked).unwrap_err());
    assert!(message.contains("2"), "{message}");
}

#[test]
fn every_cut_of_a_run_with_several_groups_is_refused() {
    let asked = files(&["a.rs", "sub/m.rs"]);
    for (end, _) in OTHER_CONFIG.char_indices().skip(1) {
        assert!(
            try_read(
                Status::Exited(1),
                &OTHER_CONFIG[..end],
                "/tmp/cb75/repo2",
                &asked
            )
            .is_err(),
            "a cut at byte {end} was read as a result"
        );
    }
}

#[test]
fn empty_output_gives_no_result_whatever_the_exit_code() {
    let asked = three();
    assert_eq!(
        try_read(Status::Exited(1), "", ROOT, &asked).unwrap_err(),
        OutputError::FindingsMissing
    );
    assert_eq!(
        try_read(Status::Exited(0), "\n", ROOT, &asked).unwrap_err(),
        OutputError::Empty
    );
}

#[test]
fn exit_one_with_no_diff_in_the_output_is_a_contradiction() {
    // rustfmt says it found something, and its output shows a clean run: no result, never a
    // clean one.
    let asked = files(&["src/formatted.rs"]);
    assert_eq!(
        try_read(Status::Exited(1), CLEAN, ROOT, &asked).unwrap_err(),
        OutputError::FindingsMissing
    );
}

#[test]
fn a_status_other_than_0_or_1_is_never_read() {
    for status in [Status::Exited(2), Status::Exited(101), Status::Killed] {
        let error = try_read(status, TWO_FILES, ROOT, &three()).unwrap_err();
        assert_eq!(error, OutputError::Failed(status));
    }
}

#[test]
fn a_path_outside_the_root_gives_no_result() {
    // Captured: a `#[path]` module that reaches a file outside the root, which rustfmt formats
    // and reports as `<root>/src/../../other/outside.rs`.
    let asked = files(&["src/leaves.rs"]);
    let message = malformed(LEAVES_ROOT, &asked);
    assert!(message.contains("outside.rs"), "{message}");
    assert!(message.contains(".."), "{message}");
    // The same run read against another root: every path is outside it.
    let message =
        reason(try_read(Status::Exited(1), TWO_FILES, "/srv/other", &three()).unwrap_err());
    assert!(message.contains("/tmp/cb75/repo/src/"), "{message}");
    assert!(message.contains("not under the root"), "{message}");
}

#[test]
fn a_root_that_only_shares_a_prefix_does_not_contain_the_path() {
    let message =
        reason(try_read(Status::Exited(1), TWO_FILES, "/tmp/cb75/rep", &three()).unwrap_err());
    assert!(message.contains("not under the root"), "{message}");
}

#[test]
fn a_file_that_asks_rustfmt_to_skip_it_does_not_spoil_the_result_of_the_others() {
    // Captured: `#![rustfmt::skip]` makes rustfmt close a group for the file and name no
    // `Formatting` line: rustfmt would change nothing in it, and the other file's diff stands.
    let asked = files(&["src/skipped.rs", "src/other.rs"]);
    let found = try_read(Status::Exited(1), SKIP_ATTRIBUTE, ROOT, &asked).unwrap();
    let paths: Vec<&str> = found
        .diagnostics
        .iter()
        .map(|finding| finding.location.as_ref().unwrap().path.as_str())
        .collect();
    assert_eq!(paths, ["src/other.rs"]);
    // Alone, it is a clean result.
    let alone = SKIP_ATTRIBUTE
        .lines()
        .take(2)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let clean = try_read(Status::Exited(0), &alone, ROOT, &files(&["src/skipped.rs"])).unwrap();
    assert!(clean.diagnostics.is_empty());
}

#[test]
fn a_file_rustfmt_skipped_is_named_and_gives_no_result() {
    // Captured: a file with a syntax error is not formatted and not named on stdout, while the
    // others are, and rustfmt still exits 1 because of the diff of the third. Reading only the
    // diffs would report the broken file as formatted.
    let asked = files(&["src/formatted.rs", "src/syntax.rs", "src/unformatted.rs"]);
    let message = malformed(SYNTAX_ERROR, &asked);
    assert!(message.contains("src/syntax.rs"), "{message}");
}

#[test]
fn a_file_that_was_asked_for_and_is_missing_from_a_clean_output_gives_no_result() {
    let asked = files(&["src/formatted.rs", "src/other.rs"]);
    let message = reason(try_read(Status::Exited(0), CLEAN, ROOT, &asked).unwrap_err());
    assert!(message.contains("src/other.rs"), "{message}");
}

#[test]
fn lines_out_of_the_grammar_are_refused() {
    let asked = files(&["src/a.rs"]);
    let closing = "Spent 0.000 secs in the parsing phase, and 0.000 secs in the formatting phase\n";
    let formatting = format!("Formatting {ROOT}/src/a.rs\n");
    let header = format!("Diff in {ROOT}/src/a.rs:1:\n");
    let bad = [
        // A line that is neither a header, a hunk line nor a progress line.
        format!("{formatting}{header}-x\n+y\nsurprise\n{closing}"),
        format!("{formatting}{header}-x\n+y\n\n{closing}"),
        format!("{formatting}warning: something\n{header}-x\n+y\n{closing}"),
        // A header that is not `Diff in <path>:<line>:`.
        format!("{formatting}Diff in {ROOT}/src/a.rs:\n-x\n+y\n{closing}"),
        format!("{formatting}Diff in {ROOT}/src/a.rs at line 1:\n-x\n+y\n{closing}"),
        format!("{formatting}Diff in {ROOT}/src/a.rs:0:\n-x\n+y\n{closing}"),
        format!("{formatting}Diff in {ROOT}/src/a.rs:one:\n-x\n+y\n{closing}"),
        // A hunk that changes nothing.
        format!("{formatting}{header} x\n y\n{closing}"),
        // A hunk with no line.
        format!("{formatting}{header}{closing}"),
        // A diff on a path with a `..` that leaves the root (one inside it is resolved).
        format!("{formatting}Diff in {ROOT}/../a.rs:1:\n-x\n+y\n{closing}"),
        // Something after the last closing line.
        format!("{formatting}{header}-x\n+y\n{closing}extra\n"),
    ];
    for output in bad {
        malformed(&output, &asked);
    }
}

#[test]
fn text_in_the_code_that_looks_like_a_line_of_rustfmt_stays_data() {
    // A line of source that reads `Diff in /etc/passwd:1:` is printed after a space, `-` or
    // `+`, so it is a hunk line and not a header.
    let output = one_hunk(
        "src/a.rs",
        1,
        &[
            "-// Diff in /etc/passwd:1:",
            "+// Diff in /etc/passwd:1: fixed",
        ],
    );
    let findings = try_read(Status::Exited(1), &output, ROOT, &files(&["src/a.rs"])).unwrap();
    assert_eq!(findings.diagnostics.len(), 1);
    let location: &Location = findings.diagnostics[0].location.as_ref().unwrap();
    assert_eq!(location.path, "src/a.rs");
}

#[test]
fn a_result_gives_no_number_without_the_files_that_were_asked() {
    let output = one_hunk("src/a.rs", 1, &["-x", "+y"]);
    let findings = try_read(Status::Exited(1), &output, ROOT, &[]).unwrap();
    assert_eq!(findings.diagnostics.len(), 1);
    assert_eq!(findings.files_checked, 0);
}

#[cfg(windows)]
#[test]
fn windows_paths_are_read_against_a_root_in_either_spelling() {
    let output = "Formatting C:\\work\\repo\\src\\a.rs\n\
                  Diff in C:\\work\\repo\\src\\a.rs:1:\n-x\n+y\n\
                  Spent 0.000 secs in the parsing phase, and 0.000 secs in the formatting phase\n";
    for root in ["C:/work/repo", "\\\\?\\C:\\work\\repo", "c:\\work\\repo"] {
        let findings = try_read(Status::Exited(1), output, root, &files(&["src/a.rs"])).unwrap();
        assert_eq!(
            findings.diagnostics[0].location.as_ref().unwrap().path,
            "src/a.rs",
            "{root}"
        );
    }
}

#[test]
fn a_module_loaded_by_a_path_attribute_is_read_under_its_resolved_path() {
    // rustfmt prints `src/sub/../shared.rs` for `#[path = "../shared.rs"] mod shared;` in
    // `src/sub/a.rs`: the file is `src/shared.rs`.
    let stdout = one_hunk("src/sub/../shared.rs", 1, &["-a", "+b"]);
    let asked = files(&["src/shared.rs"]);
    let findings = try_read(Status::Exited(1), &stdout, ROOT, &asked).unwrap();
    let location = findings.diagnostics[0].location.as_ref().unwrap();
    assert_eq!(location.path, "src/shared.rs");
}
