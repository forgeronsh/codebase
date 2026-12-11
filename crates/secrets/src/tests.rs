use std::path::Path;

use codebase_core::adapter::{Capability, OutputFormat};
use codebase_core::diagnostics::{Diagnostic, Location, Region, Severity};

use super::{CONFIGURATION, INTENTION, Mismatch, PROVIDER, Scan, ScanError, adapter, normalise};

fn scan() -> Scan {
    Scan::new(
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
            Scan::new(path, Path::new("/i"), Path::new("/s")),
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
