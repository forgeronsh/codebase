use std::collections::HashSet;
use std::path::Path;

use codebase_core::adapter::{Capability, OutputFormat};
use codebase_core::diagnostics::{Diagnostic, Location, Region, Severity};
use codebase_core::output::{self, Status};

use super::{
    CONFIGURATION, CommitId, INTENTION, Mismatch, OutsideScope, PROVIDER, Scan, ScanError, Scope,
    adapter, commit_of, normalise, normalise_commits,
};

fn scan() -> Scan {
    Scan::new(
        &Scope::Staged,
        Path::new("/tmp/codebase-secrets-1/gitleaks.toml"),
        Path::new("/tmp/codebase-secrets-1/ignore"),
        Path::new("/work/repo/.git"),
    )
    .unwrap()
}

fn leak(rule: &str, path: &str, line: u32) -> Diagnostic {
    Diagnostic::new(
        PROVIDER,
        rule,
        Severity::Error,
        format!("a secret was found by the rule `{rule}`"),
    )
    .at(Location::file(path).region(Region::line(std::num::NonZeroU32::new(line).unwrap())))
}

#[test]
fn the_adapter_serves_secrets_with_gitleaks_and_reads_its_json() {
    let adapter = adapter().unwrap();
    assert_eq!(adapter.provider(), PROVIDER);
    assert_eq!(adapter.executable(), "gitleaks");
    let granted = adapter.require(INTENTION, &[Capability::Check]).unwrap();
    assert_eq!(granted.output(), OutputFormat::GitleaksJson);
}

#[test]
fn the_scanner_is_always_told_to_redact_never_to_reach_out_and_to_ignore_allow_comments() {
    let scan = scan();
    let args = scan.args();
    for wanted in [
        "git",
        "--staged",
        "--redact=100",
        "--ignore-gitleaks-allow",
        "--report-format=json",
        "--report-path=-",
        "--no-banner",
        "--no-color",
    ] {
        assert!(
            args.iter().any(|arg| arg == wanted),
            "{wanted} is missing: {args:?}"
        );
    }
    // No option that would turn redaction down, or load another configuration, comes with it.
    assert_eq!(
        args.iter()
            .filter(|arg| arg.starts_with("--redact"))
            .count(),
        1
    );
    assert_eq!(
        args.iter()
            .filter(|arg| arg.starts_with("--config"))
            .count(),
        1
    );
    assert!(
        !args
            .iter()
            .any(|arg| arg == "--baseline-path" || arg == "-b")
    );
}

#[test]
fn the_configuration_the_ignore_file_and_the_git_directory_are_codebase_s() {
    let scan = scan();
    let args: Vec<&str> = scan.args().iter().map(String::as_str).collect();
    let n = args.len();
    assert_eq!(
        args.get(n - 5..),
        Some(
            [
                "--config",
                "/tmp/codebase-secrets-1/gitleaks.toml",
                "--gitleaks-ignore-path",
                "/tmp/codebase-secrets-1/ignore",
                "/work/repo/.git",
            ]
            .as_slice()
        )
    );
    assert_eq!(scan.output(), OutputFormat::GitleaksJson);
    assert_eq!(scan.provider(), PROVIDER);
    assert_eq!(scan.executable(), "gitleaks");
}

#[test]
fn a_configuration_path_that_is_not_text_is_refused() {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/\xff/gitleaks.toml"));
        assert!(matches!(
            Scan::new(&Scope::Staged, path, Path::new("/i"), Path::new("/s")),
            Err(ScanError::ConfigurationPath)
        ));
    }
}

#[test]
fn the_configuration_extends_the_default_rules_and_excludes_nothing() {
    let document: toml::Table = toml::from_str(CONFIGURATION).unwrap();
    let keys: Vec<&str> = document.keys().map(String::as_str).collect();
    assert_eq!(keys, ["extend", "title"]);
    let extend = document["extend"].as_table().unwrap();
    assert_eq!(extend.len(), 1, "{extend:?}");
    assert_eq!(extend["useDefault"].as_bool(), Some(true));
}

#[test]
fn only_findings_on_staged_files_are_kept_in_the_order_given() {
    let staged = vec!["b.txt".to_owned(), "a.txt".to_owned()];
    let kept = normalise(
        vec![leak("r2", "a.txt", 5), leak("r1", "b.txt", 2)],
        &staged,
    )
    .unwrap();
    assert_eq!(kept, [leak("r2", "a.txt", 5), leak("r1", "b.txt", 2)]);
}

#[test]
fn the_same_leak_reported_twice_is_one_finding() {
    let staged = vec!["a.txt".to_owned()];
    let kept = normalise(
        vec![
            leak("r", "a.txt", 5),
            leak("r", "a.txt", 5),
            leak("r", "a.txt", 6),
        ],
        &staged,
    )
    .unwrap();
    assert_eq!(kept, [leak("r", "a.txt", 5), leak("r", "a.txt", 6)]);
}

#[test]
fn a_finding_on_a_file_that_is_not_staged_is_a_report_that_cannot_be_trusted() {
    let staged = vec!["a.txt".to_owned()];
    let error = normalise(
        vec![
            leak("r", "a.txt", 1),
            leak("r", "elsewhere/secret-name.txt", 1),
        ],
        &staged,
    )
    .unwrap_err();
    assert_eq!(error, Mismatch { findings: 1 });
    // The message counts; it names no file, no rule and no line.
    let text = error.to_string();
    assert!(text.contains("1 finding"), "{text}");
    assert!(!text.contains("secret-name"), "{text}");
}

#[test]
fn a_finding_without_a_file_is_not_trusted_either() {
    let staged = vec!["a.txt".to_owned()];
    let nowhere = Diagnostic::new(PROVIDER, "r", Severity::Error, "m");
    assert!(normalise(vec![nowhere], &staged).is_err());
}

// ---- the scopes of a scan: the staged files, a range of commits, the whole history

fn id(digit: char) -> CommitId {
    CommitId::parse(&digit.to_string().repeat(40)).unwrap()
}

fn args_of(scope: &Scope) -> Vec<String> {
    Scan::new(
        scope,
        Path::new("/tmp/codebase-secrets-1/gitleaks.toml"),
        Path::new("/tmp/codebase-secrets-1/ignore"),
        Path::new("/work/repo/.git"),
    )
    .unwrap()
    .args()
    .to_vec()
}

#[test]
fn a_commit_is_a_full_object_id_in_lower_case_hex_and_nothing_else() {
    let sha1 = "a".repeat(40);
    let sha256 = "0123456789abcdef".repeat(4);
    for good in [sha1.as_str(), sha256.as_str()] {
        assert_eq!(CommitId::parse(good).unwrap().as_str(), good);
    }
    for bad in [
        "",
        "HEAD",
        "main",
        "abc1234",
        "--output=/tmp/x",
        "-p",
        &"A".repeat(40),
        &"a".repeat(39),
        &"a".repeat(41),
        &"a".repeat(63),
        &format!("{} ", "a".repeat(39)),
        &format!("{}\n", "a".repeat(39)),
        &format!("{}g", "a".repeat(39)),
        &format!("{}..{}", "a".repeat(40), "b".repeat(40)),
    ] {
        assert!(CommitId::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_staged_scope_reads_the_index_and_the_others_read_commits() {
    let staged = args_of(&Scope::Staged);
    assert_eq!(
        staged.get(..2),
        Some(["git".to_owned(), "--staged".to_owned()].as_slice())
    );
    assert!(!staged.iter().any(|arg| arg.starts_with("--log-opts")));

    let range = args_of(&Scope::Range {
        base: id('a'),
        head: id('b'),
    });
    let wanted = format!("--log-opts={}..{}", "a".repeat(40), "b".repeat(40));
    assert_eq!(range.first().map(String::as_str), Some("git"));
    assert_eq!(
        range.iter().filter(|arg| **arg == wanted).count(),
        1,
        "{range:?}"
    );
    assert!(!range.iter().any(|arg| arg == "--staged"));

    let history = args_of(&Scope::History);
    assert_eq!(
        history
            .iter()
            .filter(|arg| *arg == "--log-opts=--all")
            .count(),
        1
    );
    assert!(!history.iter().any(|arg| arg == "--staged"));
}

#[test]
fn whatever_the_scope_the_scanner_is_given_the_same_protections() {
    for scope in [
        Scope::Staged,
        Scope::Range {
            base: id('a'),
            head: id('b'),
        },
        Scope::History,
    ] {
        let args = args_of(&scope);
        for wanted in [
            "--redact=100",
            "--ignore-gitleaks-allow",
            "--report-format=json",
            "--report-path=-",
            "--no-banner",
            "--no-color",
        ] {
            assert!(args.iter().any(|arg| arg == wanted), "{scope:?}: {wanted}");
        }
        let n = args.len();
        assert_eq!(
            args.get(n - 5..).map(<[String]>::to_vec),
            Some(
                [
                    "--config",
                    "/tmp/codebase-secrets-1/gitleaks.toml",
                    "--gitleaks-ignore-path",
                    "/tmp/codebase-secrets-1/ignore",
                    "/work/repo/.git",
                ]
                .map(str::to_owned)
                .to_vec()
            ),
            "{scope:?}"
        );
        // One log option at most, and none that a revision could add to.
        assert!(
            args.iter()
                .filter(|arg| arg.starts_with("--log-opts"))
                .count()
                <= 1
        );
    }
}

fn history_findings() -> Vec<Diagnostic> {
    // Read by the core from a report of gitleaks, so that the sentence this crate takes the
    // commit from is the one the core writes.
    let report = |commit: &str, file: &str| {
        format!(
            r#"{{"RuleID": "github-pat", "File": "{file}", "StartLine": 1, "Commit": "{commit}"}}"#
        )
    };
    let text = format!(
        "[{}, {}, {}]",
        report(&"a".repeat(40), "one.txt"),
        report(&"b".repeat(40), "one.txt"),
        report(&"b".repeat(40), "two.txt")
    );
    output::read(
        OutputFormat::GitleaksJson,
        PROVIDER,
        Status::Exited(1),
        text.as_bytes(),
        &output::Asked::default(),
    )
    .unwrap()
    .diagnostics
}

#[test]
fn the_commit_of_a_finding_is_the_field_the_core_set_and_not_its_sentence() {
    let findings = history_findings();
    let commits: Vec<Option<&str>> = findings.iter().map(commit_of).collect();
    let a = "a".repeat(40);
    let b = "b".repeat(40);
    assert_eq!(
        commits,
        [Some(a.as_str()), Some(b.as_str()), Some(b.as_str())]
    );
    // A staged finding has none.
    assert_eq!(commit_of(&leak("r", "a.txt", 1)), None);
    // A sentence that says a commit names none: only the field does.
    let said = Diagnostic::new(
        "gitleaks",
        "r",
        Severity::Error,
        format!("a secret was found by the rule `r` in the commit `{a}`"),
    );
    assert_eq!(commit_of(&said), None);
}

#[test]
fn the_same_file_and_line_in_two_commits_are_two_findings() {
    let commits: HashSet<String> = ["a".repeat(40), "b".repeat(40)].into_iter().collect();
    let kept = normalise_commits(history_findings(), &commits).unwrap();
    assert_eq!(kept.len(), 3);
    // The same leak twice in a commit is one.
    let mut twice = history_findings();
    twice.extend(history_findings());
    assert_eq!(normalise_commits(twice, &commits).unwrap().len(), 3);
}

#[test]
fn a_finding_of_a_commit_outside_the_scope_is_a_report_that_cannot_be_trusted() {
    let commits: HashSet<String> = ["b".repeat(40)].into_iter().collect();
    let error = normalise_commits(history_findings(), &commits).unwrap_err();
    assert_eq!(error, OutsideScope { findings: 1 });
    // The message counts; it names no commit, no file and no rule.
    let text = error.to_string();
    assert!(text.contains("1 finding"), "{text}");
    assert!(
        !text.contains(&"a".repeat(40)) && !text.contains("one.txt"),
        "{text}"
    );
}

#[test]
fn a_finding_with_no_commit_or_no_file_is_not_trusted_for_a_scope_of_commits() {
    let commits: HashSet<String> = ["b".repeat(40)].into_iter().collect();
    // A leak that names no commit is a leak of the staged scope: not of this one.
    assert!(normalise_commits(vec![leak("r", "a.txt", 1)], &commits).is_err());
    let nowhere = Diagnostic::new(PROVIDER, "r", Severity::Error, "m");
    assert!(normalise_commits(vec![nowhere], &commits).is_err());
}

#[test]
fn a_scope_of_commits_with_nothing_in_it_has_no_findings() {
    assert!(
        normalise_commits(Vec::new(), &HashSet::new())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_scan_that_reads_merges_shows_them_as_what_they_changed_and_changes_nothing_else() {
    let plain = args_of(&Scope::History);
    let merges = Scan::new(
        &Scope::History,
        Path::new("/tmp/codebase-secrets-1/gitleaks.toml"),
        Path::new("/tmp/codebase-secrets-1/ignore"),
        Path::new("/work/repo/.git"),
    )
    .unwrap()
    .reading_merges();
    let args = merges.args();
    assert_eq!(args.len(), plain.len());
    assert!(
        args.iter()
            .any(|arg| arg == "--log-opts=--remerge-diff --all")
    );
    let others = |list: &[String]| -> Vec<String> {
        list.iter()
            .filter(|arg| !arg.starts_with("--log-opts"))
            .cloned()
            .collect()
    };
    assert_eq!(others(args), others(&plain));

    let range = Scope::Range {
        base: id('a'),
        head: id('b'),
    };
    let ranged = Scan::new(&range, Path::new("/c"), Path::new("/i"), Path::new("/s"))
        .unwrap()
        .reading_merges();
    let wanted = format!(
        "--log-opts=--remerge-diff {}..{}",
        "a".repeat(40),
        "b".repeat(40)
    );
    assert!(ranged.args().contains(&wanted));
    // Staged files have no merge: there is nothing to add.
    let staged = Scan::new(
        &Scope::Staged,
        Path::new("/c"),
        Path::new("/i"),
        Path::new("/s"),
    )
    .unwrap()
    .reading_merges();
    assert!(!staged.args().iter().any(|arg| arg.contains("remerge")));
}
