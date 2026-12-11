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
    lint_with(root, &["--json"])
}

/// `codebase lint` with `flags` in `root`, in the same environment as [`lint`].
fn lint_with(root: &Path, flags: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_codebase"))
        .arg("lint")
        .args(flags)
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

// The SARIF 2.1.0 schema (draft-04) that crates/core/tests validates against.
const SARIF_SCHEMA: &str = include_str!("../../core/tests/fixtures/sarif-schema-2.1.0.json");

/// What the vendored schema says is wrong with the document; empty when it is valid SARIF.
fn sarif_errors(document: &Value) -> Vec<String> {
    let schema: Value = serde_json::from_str(SARIF_SCHEMA).unwrap();
    let validator = jsonschema::draft4::options()
        .should_validate_formats(true)
        .build(&schema)
        .unwrap();
    validator
        .iter_errors(document)
        .map(|error| format!("{} at {}", error, error.instance_path()))
        .collect()
}

/// The log `codebase lint --sarif` printed, which must be valid SARIF 2.1.0.
fn sarif(run: &Run) -> Value {
    let log: Value = serde_json::from_str(&run.stdout)
        .unwrap_or_else(|error| panic!("not JSON ({error}): {run:?}"));
    let errors = sarif_errors(&log);
    assert!(errors.is_empty(), "not SARIF 2.1.0: {errors:?}\n{run:?}");
    log
}

/// Each result of the log as (rule, path, line, column), every run in order.
fn sarif_findings(log: &Value) -> Vec<(String, String, u64, u64)> {
    let mut found = Vec::new();
    for run in log["runs"].as_array().unwrap() {
        for result in run["results"].as_array().unwrap() {
            let region = &result["locations"][0]["physicalLocation"];
            found.push((
                result["ruleId"].as_str().unwrap().to_owned(),
                region["artifactLocation"]["uri"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
                region["region"]["startLine"].as_u64().unwrap(),
                region["region"]["startColumn"].as_u64().unwrap(),
            ));
        }
    }
    found
}

#[test]
fn sarif_is_a_valid_log_of_clippy_s_findings_with_their_central_rule_names() {
    let root = repo("sarif");
    let run = lint_with(&root, &["--sarif"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let log = sarif(&run);
    let found = sarif_findings(&log);
    let wanted: Vec<_> = expected()
        .into_iter()
        .map(|(rule, _, path, line, column)| (rule, path, line, column))
        .collect();
    assert_eq!(found, wanted, "{run:?}");
    // The central rule sits in the result's property bag beside the native `ruleId`, and only
    // the finding the map knows has one.
    let results = log["runs"][0]["results"].as_array().unwrap();
    let central: Vec<_> = results
        .iter()
        .map(|result| {
            (
                result["ruleId"].as_str().unwrap(),
                result["properties"]["centralRule"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        central,
        [
            ("unused_variables", Some("no-unused-vars")),
            ("clippy::bool_comparison", None),
            ("clippy::ptr_arg", None),
        ],
        "{run:?}"
    );
}

#[test]
fn the_sarif_log_and_the_json_document_of_a_run_hold_the_same_findings() {
    let root = repo("sarif-json");
    let as_json = lint(&root);
    let as_sarif = lint_with(&root, &["--sarif"]);
    let from_json: Vec<_> = findings(&document(&as_json))
        .into_iter()
        .map(|(rule, _, path, line, column)| (rule, path, line, column))
        .collect();
    assert_eq!(sarif_findings(&sarif(&as_sarif)), from_json, "{as_sarif:?}");
    assert_eq!(as_json.code, as_sarif.code);
}

#[test]
fn sarif_and_json_together_are_refused_with_exit_2_and_a_usage_message() {
    let root = repo("sarif-and-json");
    for flags in [["--sarif", "--json"], ["--json", "--sarif"]] {
        let run = lint_with(&root, &flags);
        assert_eq!(run.code, Some(2), "{run:?}");
        assert_eq!(run.stdout, "", "{run:?}");
        assert!(
            run.stderr.contains("--sarif") && run.stderr.contains("--json"),
            "{run:?}"
        );
    }
}

#[test]
fn a_provider_that_failed_is_a_run_that_did_not_succeed_in_the_sarif_log() {
    let root = repo("sarif-failed");
    let lib = root.join("src/lib.rs");
    let mut text = fs::read_to_string(&lib).unwrap();
    text.push_str("\npub fn typed() -> u32 {\n    \"text\"\n}\n");
    fs::write(&lib, text).unwrap();
    let run = lint_with(&root, &["--sarif"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let log = sarif(&run);
    let runs = log["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1, "{run:?}");
    assert_eq!(runs[0]["tool"]["driver"]["name"], "clippy");
    let invocation = &runs[0]["invocations"][0];
    assert_eq!(invocation["executionSuccessful"], false, "{run:?}");
    let message = invocation["toolExecutionNotifications"][0]["message"]["text"]
        .as_str()
        .unwrap();
    assert!(message.contains("E0308"), "{message}");
    assert_eq!(runs[0]["results"].as_array().unwrap().len(), 0, "{run:?}");
}

#[test]
fn a_run_that_succeeded_says_so_in_the_sarif_log() {
    let root = repo("sarif-succeeded");
    let run = lint_with(&root, &["--sarif"]);
    let log = sarif(&run);
    for run in log["runs"].as_array().unwrap() {
        assert_eq!(run["invocations"][0]["executionSuccessful"], true);
    }
}

/// The fixture with its `&Vec` argument in a module of its own, so that the file of the fix
/// clippy does not apply by itself is not also the file of one it does.
fn split_the_unsafe_fix(root: &Path) -> (PathBuf, String) {
    let lib = root.join("src/lib.rs");
    let text = fs::read_to_string(&lib).unwrap();
    let total = "pub fn total(values: &Vec<u32>) -> u32 {\n    values.iter().sum()\n}\n";
    assert!(text.contains(total));
    fs::write(
        &lib,
        format!("{}\npub mod args;\n", text.replace(total, "")),
    )
    .unwrap();
    let args = root.join("src/args.rs");
    fs::write(&args, total).unwrap();
    (args, total.to_owned())
}

#[test]
fn fix_applies_what_clippy_applies_and_leaves_the_file_of_a_fix_it_does_not_byte_identical() {
    let root = repo("fix-safe");
    let (args, before) = split_the_unsafe_fix(&root);
    let run = lint_with(&root, &["--fix", "--json"]);
    let lib = fs::read_to_string(root.join("src/lib.rs")).unwrap();
    assert!(!lib.contains("flag == true"), "{lib}\n{run:?}");
    assert_eq!(fs::read_to_string(args).unwrap(), before, "{run:?}");
    // The check that follows reports what remains, the `&Vec` argument, so the exit code is 1.
    assert_eq!(run.code, Some(1), "{run:?}");
    let rules: Vec<String> = findings(&document(&run))
        .into_iter()
        .map(|(rule, ..)| rule)
        .collect();
    assert_eq!(rules, ["clippy::ptr_arg"], "{run:?}");
}

#[test]
fn unsafe_fixes_is_refused_for_an_adapter_with_no_unsafe_level_and_nothing_is_written() {
    let root = repo("fix-unsafe-refused");
    let lib = root.join("src/lib.rs");
    let before = fs::read_to_string(&lib).unwrap();
    let run = lint_with(&root, &["--fix", "--unsafe-fixes"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("clippy"), "{run:?}");
    assert_eq!(fs::read_to_string(&lib).unwrap(), before, "{run:?}");
}

/// `codebase lint --fix` in `root`, as [`lint_with`] runs it.
fn fix(root: &Path) -> Run {
    lint_with(root, &["--fix", "--json"])
}

/// B2 with the real tool (CB-219): a git-ignored module that clippy fixes is put back and
/// reported, and `src/lib.rs`, which declares it, is still there and fixed.
#[test]
fn a_git_ignored_module_clippy_fixes_is_put_back_and_the_selection_is_kept() {
    let root = repo("fix-ignored-module");
    fs::write(root.join(".gitignore"), "/target\nsrc/generated.rs\n").unwrap();
    let generated = "pub fn generated(flag: bool) -> bool {\n    flag == true\n}\n";
    fs::write(root.join("src/generated.rs"), generated).unwrap();
    let lib = root.join("src/lib.rs");
    let text = fs::read_to_string(&lib).unwrap();
    fs::write(&lib, format!("{text}\npub mod generated;\n")).unwrap();
    let run = fix(&root);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("src/generated.rs"), "{run:?}");
    assert_eq!(
        fs::read_to_string(root.join("src/generated.rs")).unwrap(),
        generated,
        "{run:?}"
    );
    let after = fs::read_to_string(&lib).unwrap();
    assert!(after.contains("pub mod generated;"), "{run:?}");
    assert!(
        !after.contains("flag == true"),
        "the selection is fixed: {run:?}"
    );
}

/// B2 with a build script (CB-219): the script writes a `.rs` file into `OUT_DIR`, under
/// `target/`. A second `--fix` finds it there, and must neither trip on it nor remove a source
/// file.
#[test]
fn a_build_script_output_under_target_does_not_make_the_guard_remove_sources() {
    let root = repo("fix-build-script");
    fs::write(
        root.join("build.rs"),
        "fn main() {\n    let out = std::env::var(\"OUT_DIR\").unwrap();\n    \
         std::fs::write(format!(\"{out}/built.rs\"), \"pub const BUILT: u32 = 1;\\n\").unwrap();\n}\n",
    )
    .unwrap();
    let lib = root.join("src/lib.rs");
    let text = fs::read_to_string(&lib).unwrap();
    fs::write(
        &lib,
        format!("{text}\ninclude!(concat!(env!(\"OUT_DIR\"), \"/built.rs\"));\n"),
    )
    .unwrap();
    for round in ["first", "second"] {
        let run = fix(&root);
        for file in ["build.rs", "src/lib.rs"] {
            assert!(root.join(file).exists(), "{round} run, {file}: {run:?}");
        }
        assert_ne!(run.code, Some(2), "{round} run: {run:?}");
        assert!(
            !run.stderr.contains("target/"),
            "{round} run named a build artefact: {run:?}"
        );
    }
}

#[test]
fn a_clippy_run_does_not_print_a_count_of_files_it_does_not_know() {
    let root = repo("count-unknown");
    let run = lint_with(&root, &[]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let text = format!("{}{}", run.stdout, run.stderr);
    assert!(!text.contains("0 files checked"), "{run:?}");
    assert!(!text.contains("files checked"), "{run:?}");
    // The JSON document keeps its field, with the value it has when the count is not known.
    let json = lint(&root);
    assert_eq!(document(&json)["summary"]["files_checked"], 0, "{json:?}");
}
