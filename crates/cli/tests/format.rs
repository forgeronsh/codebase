//! `codebase format --check` and `--fix` end to end, on the real rustfmt of `rust-toolchain.toml`: the binary,
//! a copy of the Rust fixture (`tests/fixtures/format`, a small crate with one formatted and one
//! unformatted file), and the adapter that routes the `format` intention of Rust files to rustfmt.
//!
//! The repository is copied under `CARGO_TARGET_TMPDIR`, which is inside the clone, so rustup
//! finds the clone's `rust-toolchain.toml` there, and a run leaves the clone untouched.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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

/// The unformatted file of the fixture, as it is committed.
const UNFORMATTED: &str = include_str!("fixtures/format/src/unformatted.rs");

/// The formatted file of the fixture, as it is committed.
const FORMATTED: &str = include_str!("fixtures/format/src/formatted.rs");

/// A file that is formatted, and the same file once changed so that rustfmt would rewrite it.
const OTHER_FORMATTED: &str = "pub fn other(a: i32) -> i32 {\n    a\n}\n";
const OTHER_UNFORMATTED: &str = "pub fn other(a:i32)->i32{a}\n";

/// A copy of the format fixture, a git repository whose files are not yet added.
struct Repo {
    root: PathBuf,
}

impl Repo {
    fn new(test: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("format")
            .join(test);
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        copy_tree(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/format"),
            &root,
        );
        git(&root, &["init", "-q", "-b", "main"]);
        Self { root }
    }

    /// Commits everything, as the base a later change is measured against.
    fn commit_all(&self, message: &str) {
        git(&self.root, &["add", "-A"]);
        git(
            &self.root,
            &[
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "-m",
                message,
            ],
        );
    }

    /// A repository whose base commit holds the fixture and a formatted `src/other.rs`: the
    /// fixture's `src/unformatted.rs` is unformatted at the base and stays as it is.
    fn with_base(test: &str) -> Self {
        let repo = Self::new(test);
        repo.write("src/other.rs", OTHER_FORMATTED);
        repo.commit_all("base");
        repo
    }

    fn write(&self, file: &str, text: &str) {
        fs::write(self.root.join(file), text).unwrap();
    }

    fn codebase(&self, args: &[&str]) -> Run {
        let output = Command::new(env!("CARGO_BIN_EXE_codebase"))
            .args(args)
            .current_dir(&self.root)
            .env("NO_COLOR", "1")
            .env_remove("FORCE_COLOR")
            .env_remove("CLICOLOR_FORCE")
            .output()
            .unwrap();
        Run::from(output)
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.root.join(file)).unwrap()
    }

    /// Formats the files as rustfmt writes them, with the same rustfmt the check runs.
    fn format_with_rustfmt(&self, files: &[&str]) {
        let status = Command::new("rustfmt")
            .arg("--")
            .args(files)
            .current_dir(&self.root)
            .status()
            .unwrap();
        assert!(status.success());
    }
}

#[derive(Debug)]
struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

impl From<Output> for Run {
    fn from(output: Output) -> Self {
        Self {
            code: output.status.code(),
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
        }
    }
}

impl Run {
    fn document(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|error| panic!("not JSON ({error}): {self:?}"))
    }
}

#[test]
fn the_unformatted_file_is_one_finding_and_the_formatted_one_none() {
    let repo = Repo::new("one-finding");
    let run = repo.codebase(&["format", "--check", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = run.document();
    assert_eq!(document["schema"], "codebase.diagnostics/v1");
    assert_eq!(document["ok"], false);
    assert_eq!(document["exit"], 1);
    assert_eq!(document["failed"].as_array().unwrap().len(), 0, "{run:?}");
    let diagnostics = document["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{run:?}");
    let finding = &diagnostics[0];
    assert_eq!(finding["provider"], "rustfmt");
    assert_eq!(finding["rule"], "format");
    assert_eq!(finding["severity"], "error");
    assert_eq!(finding["location"]["path"], "src/unformatted.rs");
    assert_eq!(finding["location"]["line"], 1);
    // Three files were asked of rustfmt: the library, which declares the two others, and them.
    assert_eq!(document["summary"]["files_checked"], 3, "{run:?}");
}

#[test]
fn the_terminal_view_names_the_file_and_the_check_fails() {
    let repo = Repo::new("terminal");
    let run = repo.codebase(&["format", "--check"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stdout.contains("src/unformatted.rs"), "{run:?}");
    assert!(!run.stdout.contains("src/formatted.rs"), "{run:?}");
}

#[test]
fn the_fixture_once_formatted_passes() {
    let repo = Repo::new("formatted");
    repo.format_with_rustfmt(&["src/unformatted.rs"]);
    let run = repo.codebase(&["format", "--check"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    let json = repo.codebase(&["format", "--check", "--json"]);
    assert_eq!(json.code, Some(0), "{json:?}");
    let document = json.document();
    assert_eq!(document["ok"], true);
    assert_eq!(document["diagnostics"].as_array().unwrap().len(), 0);
}

#[test]
fn a_file_rustfmt_cannot_parse_gives_exit_2_and_never_a_clean_result() {
    let repo = Repo::new("syntax-error");
    repo.format_with_rustfmt(&["src/unformatted.rs"]);
    repo.write("src/broken.rs", "fn broken( {\n");
    let run = repo.codebase(&["format", "--check", "--json"]);
    // rustfmt exits 1 and prints the syntax error on stderr: no stdout line names the file.
    assert_eq!(run.code, Some(2), "{run:?}");
    let document = run.document();
    assert_eq!(document["ok"], false);
    let failed = document["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 1, "{run:?}");
    assert_eq!(failed[0]["adapter"], "rustfmt");
    assert_eq!(failed[0]["reason"], "unreadable");
    assert!(
        failed[0]["message"]
            .as_str()
            .unwrap()
            .contains("src/broken.rs"),
        "{run:?}"
    );
}

#[test]
fn format_without_a_mode_gives_no_result() {
    let repo = Repo::new("no-mode");
    let run = repo.codebase(&["format"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("--check"), "{run:?}");
    assert!(run.stderr.contains("--fix"), "{run:?}");
}

#[test]
fn an_unknown_option_gives_no_result() {
    let repo = Repo::new("unknown-option");
    for mode in ["--check", "--fix"] {
        let run = repo.codebase(&["format", mode, "--write"]);
        assert_eq!(run.code, Some(2), "{run:?}");
        assert!(run.stdout.is_empty(), "{run:?}");
        assert!(run.stderr.contains("--write"), "{run:?}");
    }
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
}

#[test]
fn check_and_fix_together_give_no_result_and_change_nothing() {
    let repo = Repo::new("both-modes");
    let run = repo.codebase(&["format", "--check", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("--check"), "{run:?}");
    assert!(run.stderr.contains("--fix"), "{run:?}");
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
}

#[test]
fn a_repository_without_a_format_adapter_gives_no_result() {
    let repo = Repo::new("no-adapter");
    repo.write(".codebase/config.toml", "[limits]\ntimeout_seconds = 60\n");
    let run = repo.codebase(&["format", "--check"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("intentions.format"), "{run:?}");
}

/// What rustfmt writes for the unformatted file, from a second copy of the fixture, so that the
/// expected text is the real rustfmt's and not a literal of this test.
fn formatted_by_rustfmt(test: &str) -> String {
    let reference = Repo::new(&format!("{test}-reference"));
    reference.format_with_rustfmt(&["src/unformatted.rs"]);
    reference.read("src/unformatted.rs")
}

#[test]
fn fix_formats_the_unformatted_file_and_leaves_the_formatted_one_byte_identical() {
    let repo = Repo::new("fix");
    let expected = formatted_by_rustfmt("fix");
    assert_ne!(expected, UNFORMATTED, "the fixture must need formatting");
    let run = repo.codebase(&["format", "--fix"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(repo.read("src/unformatted.rs"), expected);
    assert_eq!(
        repo.read("src/formatted.rs").as_bytes(),
        FORMATTED.as_bytes()
    );
    // The exit code says the repository is formatted: the check agrees, and so does a second fix.
    assert_eq!(repo.codebase(&["format", "--check"]).code, Some(0));
    let again = repo.codebase(&["format", "--fix"]);
    assert_eq!(again.code, Some(0), "{again:?}");
    assert_eq!(repo.read("src/unformatted.rs"), expected);
}

#[test]
fn fix_reports_the_check_that_follows_it() {
    let repo = Repo::new("fix-json");
    let run = repo.codebase(&["format", "--fix", "--json"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    let document = run.document();
    assert_eq!(document["ok"], true);
    assert_eq!(document["exit"], 0);
    assert_eq!(document["diagnostics"].as_array().unwrap().len(), 0);
    assert_eq!(document["failed"].as_array().unwrap().len(), 0);
    assert_eq!(document["summary"]["files_checked"], 3, "{run:?}");
}

/// The fixture's adapter with `edit` applied to its text.
fn adapter_with(repo: &Repo, edit: impl Fn(&str) -> String) {
    let file = ".codebase/adapters/rustfmt.toml";
    let text = edit(&repo.read(file));
    repo.write(file, &text);
}

#[test]
fn an_adapter_without_fix_gives_exit_2_before_any_provider_runs() {
    let repo = Repo::new("no-fix");
    // A provider that cannot be found would be recorded as a failed run on stdout: the refusal
    // comes first, so stdout stays empty and the message is the adapter's.
    adapter_with(&repo, |text| {
        text.replace("\"check\", \"fix\", ", "\"check\", ")
            .replace("fix = [\"--\"]\n", "")
            .replace(
                "executable = \"rustfmt\"",
                "executable = \"no-such-formatter\"",
            )
    });
    let run = repo.codebase(&["format", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("`rustfmt`"), "{run:?}");
    assert!(run.stderr.contains("`fix`"), "{run:?}");
    assert!(!run.stderr.contains("cannot be found"), "{run:?}");
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
}

#[test]
fn an_adapter_that_cannot_limit_its_fix_to_files_gives_exit_2_and_writes_nothing() {
    // A workspace-scoped fix gets no file list: it would write what the selection leaves out.
    let repo = Repo::new("workspace-fix");
    adapter_with(&repo, |text| {
        text.replace("\"check\", \"fix\", \"files\", ", "\"check\", \"fix\", ")
            .replace("scope = \"files\"\n", "")
            .replace(", \"--\", \"{files}\"]", "]")
    });
    let run = repo.codebase(&["format", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("`rustfmt`"), "{run:?}");
    assert!(run.stderr.contains("workspace"), "{run:?}");
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
}

/// The fixture with one workspace-scoped adapter and no routing: a run of a single adapter.
fn single_workspace_adapter(repo: &Repo, fix: bool) {
    repo.write(
        ".codebase/config.toml",
        "[intentions.format]\nadapter = \"rustfmt\"\n",
    );
    adapter_with(repo, |text| {
        let text = text
            .replace("\"check\", \"fix\", \"files\", ", "\"check\", ")
            .replace("scope = \"files\"\n", "")
            .replace(", \"--\", \"{files}\"]", "]");
        if fix {
            text.replace("\"check\", ", "\"check\", \"fix\", ")
        } else {
            text.replace("fix = [\"--\"]\n", "")
        }
    });
}

#[test]
fn the_refusal_of_a_fix_for_a_single_adapter_names_the_cause_it_has() {
    // Without the capability `fix`, that is the cause, not the scope.
    let repo = Repo::new("single-no-fix");
    single_workspace_adapter(&repo, false);
    let run = repo.codebase(&["format", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("`fix`"), "{run:?}");
    assert!(!run.stderr.contains("`workspace`"), "{run:?}");
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
    // With it, the scope is.
    let repo = Repo::new("single-fix");
    single_workspace_adapter(&repo, true);
    let run = repo.codebase(&["format", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("workspace"), "{run:?}");
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
}

#[test]
fn a_file_fix_that_does_not_end_with_the_end_of_options_gives_exit_2_and_writes_nothing() {
    // The files follow the fix arguments: without `--` a file named like an option is read as one.
    let repo = Repo::new("fix-without-dashes");
    adapter_with(&repo, |text| {
        text.replace("fix = [\"--\"]", "fix = [\"--edition\", \"2024\"]")
    });
    let run = repo.codebase(&["format", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("`rustfmt`"), "{run:?}");
    assert!(run.stderr.contains("`--`"), "{run:?}");
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
}

#[test]
fn a_file_outside_the_selection_that_no_selected_file_declares_is_left_unchanged() {
    let repo = Repo::new("outside");
    let expected = formatted_by_rustfmt("outside");
    repo.write(".gitignore", "src/ignored.rs\n");
    repo.write("src/ignored.rs", "pub fn x(a:i32)->i32{a}\n");
    let run = repo.codebase(&["format", "--fix"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(repo.read("src/unformatted.rs"), expected);
    assert_eq!(repo.read("src/ignored.rs"), "pub fn x(a:i32)->i32{a}\n");
}

#[test]
fn a_module_that_a_selected_file_declares_and_the_selection_leaves_out_is_never_written() {
    // rustfmt follows `mod` declarations: given `src/lib.rs` it would also rewrite the ignored
    // module. The run refuses before writing anything, and says which file it would have reached.
    let repo = Repo::new("declared-outside");
    repo.write(".gitignore", "src/ignored.rs\n");
    repo.write("src/ignored.rs", "pub fn x(a:i32)->i32{a}\n");
    repo.write(
        "src/lib.rs",
        "pub mod formatted;\npub mod ignored;\npub mod unformatted;\n",
    );
    let run = repo.codebase(&["format", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("src/ignored.rs"), "{run:?}");
    assert!(run.stderr.contains("`rustfmt`"), "{run:?}");
    assert_eq!(repo.read("src/ignored.rs"), "pub fn x(a:i32)->i32{a}\n");
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
}

#[test]
fn a_declared_module_the_selection_leaves_out_but_rustfmt_would_not_change_does_not_block_the_fix()
{
    let repo = Repo::new("declared-outside-clean");
    let expected = formatted_by_rustfmt("declared-outside-clean");
    repo.write(".gitignore", "src/ignored.rs\n");
    repo.write("src/ignored.rs", "pub fn x(a: i32) -> i32 {\n    a\n}\n");
    repo.write(
        "src/lib.rs",
        "pub mod formatted;\npub mod ignored;\npub mod unformatted;\n",
    );
    let run = repo.codebase(&["format", "--fix"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(repo.read("src/unformatted.rs"), expected);
    assert_eq!(
        repo.read("src/ignored.rs"),
        "pub fn x(a: i32) -> i32 {\n    a\n}\n"
    );
}

#[test]
fn a_file_rustfmt_cannot_parse_gives_exit_2_after_a_fix() {
    let repo = Repo::new("fix-syntax-error");
    repo.write("src/broken.rs", "fn broken( {\n");
    let run = repo.codebase(&["format", "--fix", "--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let document = run.document();
    assert_eq!(document["ok"], false);
    assert!(
        !document["failed"].as_array().unwrap().is_empty(),
        "{run:?}"
    );
    assert_eq!(document["failed"][0]["adapter"], "rustfmt");
    // The check that comes before the fix gave no result, so the adapter is not fixed at all: the
    // broken file is not rewritten, and neither is the unformatted file next to it.
    assert_eq!(repo.read("src/broken.rs"), "fn broken( {\n");
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
}

#[test]
fn a_fix_that_leaves_a_file_unformatted_gives_exit_1_from_the_check_that_follows() {
    // `rustfmt --version` ends with code 0 and writes nothing: the fix did not do its work, and
    // the exit code is the check's, not the fix's.
    let repo = Repo::new("fix-does-nothing");
    adapter_with(&repo, |text| {
        text.replace("fix = [\"--\"]", "fix = [\"--version\", \"--\"]")
    });
    let run = repo.codebase(&["format", "--fix", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = run.document();
    assert_eq!(document["failed"].as_array().unwrap().len(), 0, "{run:?}");
    let diagnostics = document["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{run:?}");
    assert_eq!(diagnostics[0]["location"]["path"], "src/unformatted.rs");
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
}

#[test]
fn a_fix_that_does_not_end_normally_is_a_failed_provider_and_gives_exit_2() {
    // `rustfmt --check` ends with code 1 on the unformatted file and writes nothing.
    let repo = Repo::new("fix-fails");
    adapter_with(&repo, |text| {
        text.replace("fix = [\"--\"]", "fix = [\"--check\", \"--\"]")
    });
    let run = repo.codebase(&["format", "--fix", "--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    let document = run.document();
    let failed = document["failed"].as_array().unwrap();
    assert_eq!(failed.len(), 1, "{run:?}");
    assert_eq!(failed[0]["adapter"], "rustfmt");
    assert_eq!(failed[0]["reason"], "exit_code");
    assert!(
        failed[0]["command"].as_str().unwrap().contains("--check"),
        "{run:?}"
    );
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
}

/// The paths of the findings of a `--json` result, in the order given.
fn found(run: &Run) -> Vec<String> {
    run.document()["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["location"]["path"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn changed_check_reports_only_the_file_changed_against_the_base() {
    let repo = Repo::with_base("changed-check");
    repo.write("src/other.rs", OTHER_UNFORMATTED);
    // Without the scope both unformatted files are reported: the fixture's has not changed.
    let whole = repo.codebase(&["format", "--check", "--json"]);
    assert_eq!(found(&whole), ["src/other.rs", "src/unformatted.rs"]);
    let run = repo.codebase(&["format", "--changed", "--check", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(found(&run), ["src/other.rs"], "{run:?}");
    assert_eq!(run.document()["summary"]["files_checked"], 1, "{run:?}");
}

#[test]
fn a_new_file_git_does_not_ignore_is_changed_and_an_ignored_one_is_not() {
    let repo = Repo::with_base("changed-new");
    repo.write(".gitignore", "src/ignored.rs\n");
    repo.write("src/added.rs", OTHER_UNFORMATTED);
    repo.write("src/ignored.rs", OTHER_UNFORMATTED);
    let run = repo.codebase(&["format", "--changed", "--check", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(found(&run), ["src/added.rs"], "{run:?}");
}

#[test]
fn changed_fix_formats_the_changed_file_and_leaves_the_other_byte_identical() {
    let repo = Repo::with_base("changed-fix");
    repo.write("src/other.rs", OTHER_UNFORMATTED);
    let run = repo.codebase(&["format", "--changed", "--fix"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(repo.read("src/other.rs"), OTHER_FORMATTED);
    assert_eq!(
        repo.read("src/unformatted.rs").as_bytes(),
        UNFORMATTED.as_bytes()
    );
}

#[test]
fn the_default_base_is_the_merge_base_with_the_default_branch_committed_or_not() {
    let repo = Repo::with_base("changed-branch");
    git(&repo.root, &["checkout", "-q", "-b", "feature"]);
    repo.write("src/other.rs", OTHER_UNFORMATTED);
    repo.commit_all("a committed change");
    // The default branch moves on: what it gained is not this branch's change.
    git(&repo.root, &["checkout", "-q", "main"]);
    repo.write("src/main_only.rs", OTHER_UNFORMATTED);
    repo.commit_all("a change of the default branch");
    git(&repo.root, &["checkout", "-q", "feature"]);
    // A change not committed yet, in a file the branch has not touched.
    repo.write(
        "src/lib.rs",
        "pub mod formatted;\npub mod unformatted;\n\n\n",
    );
    repo.write("src/uncommitted.rs", OTHER_UNFORMATTED);
    let run = repo.codebase(&["format", "--changed", "--check", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(
        found(&run),
        ["src/lib.rs", "src/other.rs", "src/uncommitted.rs"],
        "{run:?}"
    );
}

#[test]
fn base_replaces_the_default_base_with_the_one_named() {
    let repo = Repo::with_base("changed-base");
    git(&repo.root, &["checkout", "-q", "-b", "feature"]);
    repo.write("src/other.rs", OTHER_UNFORMATTED);
    repo.commit_all("a committed change");
    repo.write("src/uncommitted.rs", OTHER_UNFORMATTED);
    let from_head = repo.codebase(&["format", "--changed", "--base", "HEAD", "--check", "--json"]);
    assert_eq!(from_head.code, Some(1), "{from_head:?}");
    assert_eq!(found(&from_head), ["src/uncommitted.rs"], "{from_head:?}");
    let from_main = repo.codebase(&["format", "--changed", "--base", "main", "--check", "--json"]);
    assert_eq!(
        found(&from_main),
        ["src/other.rs", "src/uncommitted.rs"],
        "{from_main:?}"
    );
}

#[test]
fn a_base_git_does_not_know_gives_exit_2_with_its_name_and_changes_nothing() {
    let repo = Repo::with_base("changed-unknown-base");
    repo.write("src/other.rs", OTHER_UNFORMATTED);
    for mode in ["--check", "--fix"] {
        let run = repo.codebase(&["format", "--changed", "--base", "no-such-ref", mode]);
        assert_eq!(run.code, Some(2), "{run:?}");
        assert!(run.stdout.is_empty(), "{run:?}");
        assert!(run.stderr.contains("no-such-ref"), "{run:?}");
    }
    // A base that reads as an option is a name git does not know, never an option.
    let run = repo.codebase(&["format", "--changed", "--base", "--output=x", "--check"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("--output=x"), "{run:?}");
    assert_eq!(repo.read("src/other.rs"), OTHER_UNFORMATTED);
}

#[test]
fn base_without_changed_or_without_a_value_gives_no_result() {
    let repo = Repo::with_base("changed-base-usage");
    let alone = repo.codebase(&["format", "--base", "main", "--check"]);
    assert_eq!(alone.code, Some(2), "{alone:?}");
    assert!(alone.stdout.is_empty(), "{alone:?}");
    assert!(alone.stderr.contains("--changed"), "{alone:?}");
    let valueless = repo.codebase(&["format", "--changed", "--check", "--base"]);
    assert_eq!(valueless.code, Some(2), "{valueless:?}");
    assert!(valueless.stderr.contains("--base"), "{valueless:?}");
}

#[test]
fn a_deleted_file_is_not_given_to_the_provider_and_nothing_else_changed_exits_0() {
    let repo = Repo::with_base("changed-deleted");
    fs::remove_file(repo.root.join("src/other.rs")).unwrap();
    for mode in ["--check", "--fix"] {
        let run = repo.codebase(&["format", "--changed", mode, "--json"]);
        assert_eq!(run.code, Some(0), "{mode}: {run:?}");
        let document = run.document();
        assert_eq!(document["summary"]["files_checked"], 0, "{run:?}");
        assert_eq!(document["failed"].as_array().unwrap().len(), 0, "{run:?}");
    }
}

#[test]
fn without_a_default_branch_git_can_name_the_run_asks_for_a_base() {
    let repo = Repo::with_base("changed-no-default");
    git(&repo.root, &["branch", "-q", "-m", "trunk"]);
    repo.write("src/other.rs", OTHER_UNFORMATTED);
    let run = repo.codebase(&["format", "--changed", "--check"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("--base"), "{run:?}");
    let named = repo.codebase(&["format", "--changed", "--base", "HEAD", "--check", "--json"]);
    assert_eq!(found(&named), ["src/other.rs"], "{named:?}");
}
