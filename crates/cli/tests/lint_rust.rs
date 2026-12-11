//! `codebase lint` end to end on the real clippy of `rust-toolchain.toml`: the binary, a copy of
//! the Rust lint fixture (`tests/fixtures/lint-rust`, a crate holding the three Rust defects of
//! spike 01), and the adapter that routes the `lint` intention of Rust files to
//! `cargo clippy -- -D warnings`.
//!
//! The repository is copied under `CARGO_TARGET_TMPDIR`, which is inside the clone, so rustup
//! finds the clone's `rust-toolchain.toml` there, and a run leaves the clone untouched.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Runs git in `root`, away from any repository the test itself runs in.
fn git(root: &Path, args: &[&str]) {
    let mut git = Command::new("git");
    git.args(args).current_dir(root);
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
    ] {
        git.env_remove(name);
    }
    assert!(git.status().unwrap().success(), "git {args:?}");
}

/// A copy of the lint fixture, a git repository whose files are not yet added.
fn repo(test: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("lint-rust")
        .join(test);
    if root.exists() {
        fs::remove_dir_all(&root).unwrap();
    }
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lint-rust"),
        &root,
    );
    git(&root, &["init", "-q"]);
    root
}

#[derive(Debug)]
struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// `codebase lint --json` in `root`. The variables cargo sets for this test that would steer
/// the fixture's own build elsewhere are cleared, so that it builds in its own `target`.
fn lint(root: &Path) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_codebase"))
        .args(["lint", "--json"])
        .current_dir(root)
        .env("NO_COLOR", "1")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET_DIR")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTC_WRAPPER")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .output()
        .unwrap();
    Run {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

fn document(run: &Run) -> Value {
    serde_json::from_str(&run.stdout).unwrap_or_else(|error| panic!("not JSON ({error}): {run:?}"))
}

/// Each finding as (rule, severity, path, line, column).
fn findings(document: &Value) -> Vec<(String, String, String, u64, u64)> {
    document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            let location = &d["location"];
            (
                d["rule"].as_str().unwrap().to_owned(),
                d["severity"].as_str().unwrap().to_owned(),
                location["path"].as_str().unwrap().to_owned(),
                location["line"].as_u64().unwrap(),
                location["column"].as_u64().unwrap(),
            )
        })
        .collect()
}

fn expected() -> Vec<(String, String, String, u64, u64)> {
    [
        ("unused_variables", 5, 9),
        ("clippy::bool_comparison", 10, 5),
        ("clippy::ptr_arg", 13, 22),
    ]
    .into_iter()
    .map(|(rule, line, column)| {
        (
            rule.to_owned(),
            "error".to_owned(),
            "src/lib.rs".to_owned(),
            line,
            column,
        )
    })
    .collect()
}

#[test]
fn clippy_gives_one_error_per_defect_and_lint_exits_1() {
    let root = repo("findings");
    let run = lint(&root);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = document(&run);
    assert_eq!(document["failed"].as_array().unwrap().len(), 0, "{run:?}");
    assert_eq!(findings(&document), expected(), "{run:?}");
}

#[test]
fn the_suggestion_for_a_comparison_with_true_is_a_safe_fix() {
    let root = repo("fix");
    let run = lint(&root);
    let document = document(&run);
    let comparison = document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["rule"] == "clippy::bool_comparison")
        .unwrap_or_else(|| panic!("no bool_comparison: {run:?}"));
    let fix = &comparison["fix"];
    assert_eq!(fix["safe"], true, "{fix}");
    let edits = fix["edits"].as_array().unwrap();
    assert_eq!(edits.len(), 1, "{fix}");
    assert_eq!(edits[0]["path"], "src/lib.rs");
    assert_eq!(edits[0]["line"], 10);
    assert_eq!(edits[0]["column"], 5);
    assert_eq!(edits[0]["end_column"], 17);
    assert_eq!(edits[0]["text"], "flag");
}

#[test]
fn a_second_run_from_cargo_s_cache_gives_the_same_findings_once_each() {
    let root = repo("warm");
    let cold = lint(&root);
    let warm = lint(&root);
    assert_eq!(warm.code, Some(1), "{warm:?}");
    // cargo replays each message for the lib and the lib test target, and again from its cache.
    assert_eq!(findings(&document(&warm)), expected(), "{warm:?}");
    assert_eq!(findings(&document(&cold)), findings(&document(&warm)));
}

#[test]
fn a_type_error_gives_exit_2_and_no_clean_result() {
    let root = repo("type-error");
    let lib = root.join("src/lib.rs");
    let mut text = fs::read_to_string(&lib).unwrap();
    text.push_str("\npub fn typed() -> u32 {\n    \"text\"\n}\n");
    fs::write(&lib, text).unwrap();
    let run = lint(&root);
    assert_eq!(run.code, Some(2), "{run:?}");
    if !run.stdout.is_empty() {
        let document = document(&run);
        assert_eq!(document["ok"], false, "{run:?}");
        assert_eq!(document["failed"].as_array().unwrap().len(), 1, "{run:?}");
    }
    assert!(
        run.stderr.contains("E0308") || run.stdout.contains("E0308"),
        "{run:?}"
    );
}

/// Declares, in the fixture's adapter, the command that prints the provider's version (the
/// arguments given to its executable), or none.
fn declare_version(root: &Path, version: Option<&[&str]>) {
    let path = root.join(".codebase/adapters/clippy.toml");
    let text = fs::read_to_string(&path).unwrap();
    let mut lines: Vec<String> = text
        .lines()
        .filter(|line| !line.starts_with("version ="))
        .map(str::to_owned)
        .collect();
    if let Some(args) = version {
        let quoted: Vec<String> = args.iter().map(|arg| format!("\"{arg}\"")).collect();
        let at = lines
            .iter()
            .position(|line| line.starts_with("executable ="))
            .unwrap();
        lines.insert(at + 1, format!("version = [{}]", quoted.join(", ")));
    }
    fs::write(path, lines.join("\n") + "\n").unwrap();
}

/// The central rule of the finding whose native rule is `rule`.
fn central_of(document: &Value, rule: &str) -> Value {
    document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["rule"] == rule)
        .unwrap_or_else(|| panic!("no {rule}: {document}"))["central_rule"]
        .clone()
}

#[test]
fn the_unused_variable_has_the_central_rule_no_unused_vars_beside_its_native_id() {
    let root = repo("central");
    declare_version(&root, Some(&["clippy", "--version"]));
    let run = lint(&root);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = document(&run);
    let unused = document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["rule"] == "unused_variables")
        .unwrap();
    assert_eq!(unused["central_rule"], "no-unused-vars", "{run:?}");
    assert_eq!(unused["rule"], "unused_variables");
    assert_eq!(document["rule_map"]["not_covered"], serde_json::json!([]));
}

#[test]
fn a_native_rule_the_map_does_not_know_has_no_central_name_and_the_document_says_so() {
    let root = repo("unknown-rule");
    declare_version(&root, Some(&["clippy", "--version"]));
    let document = document(&lint(&root));
    assert_eq!(
        central_of(&document, "clippy::bool_comparison"),
        Value::Null
    );
    assert_eq!(central_of(&document, "clippy::ptr_arg"), Value::Null);
    assert_eq!(
        document["rule_map"]["unknown_rules"],
        serde_json::json!([
            {"provider": "clippy", "rule": "clippy::bool_comparison"},
            {"provider": "clippy", "rule": "clippy::ptr_arg"},
        ])
    );
}

#[test]
fn a_tool_version_the_map_does_not_cover_gives_no_central_names_and_the_document_says_so() {
    let root = repo("version-not-covered");
    // `cargo --version` prints cargo's own version, which is not one the map was written for.
    declare_version(&root, Some(&["--version"]));
    let run = lint(&root);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = document(&run);
    for finding in document["diagnostics"].as_array().unwrap() {
        assert_eq!(finding["central_rule"], Value::Null, "{finding}");
    }
    let not_covered = document["rule_map"]["not_covered"].as_array().unwrap();
    assert_eq!(not_covered.len(), 1, "{run:?}");
    assert_eq!(not_covered[0]["provider"], "clippy");
    assert_eq!(not_covered[0]["reason"], "version_not_covered");
    let version = not_covered[0]["tool_version"].as_str().unwrap();
    assert!(version.starts_with("1."), "{version}");
    // Nothing is said of unknown rules when the whole tool is not covered.
    assert_eq!(document["rule_map"]["unknown_rules"], serde_json::json!([]));
}

#[test]
fn an_adapter_that_declares_no_version_command_gives_no_central_names_and_says_so() {
    let root = repo("version-undeclared");
    declare_version(&root, None);
    let document = document(&lint(&root));
    for finding in document["diagnostics"].as_array().unwrap() {
        assert_eq!(finding["central_rule"], Value::Null, "{finding}");
    }
    let not_covered = document["rule_map"]["not_covered"].as_array().unwrap();
    assert_eq!(not_covered.len(), 1, "{document}");
    assert_eq!(not_covered[0]["reason"], "version_unknown");
    assert_eq!(not_covered[0]["tool_version"], Value::Null);
}

#[test]
fn a_version_command_that_fails_is_a_version_unknown_not_a_failed_lint() {
    let root = repo("version-fails");
    declare_version(&root, Some(&["no-such-subcommand-of-cargo"]));
    let run = lint(&root);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = document(&run);
    assert_eq!(document["failed"], serde_json::json!([]), "{run:?}");
    let not_covered = document["rule_map"]["not_covered"].as_array().unwrap();
    assert_eq!(not_covered[0]["reason"], "version_unknown", "{run:?}");
}
