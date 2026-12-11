//! `codebase format --check` end to end, on the real rustfmt of `rust-toolchain.toml`: the binary,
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
        git(&root, &["init", "-q"]);
        Self { root }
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
fn format_without_check_gives_no_result() {
    let repo = Repo::new("no-check");
    let run = repo.codebase(&["format"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("--check"), "{run:?}");
}

#[test]
fn an_unknown_option_gives_no_result() {
    let repo = Repo::new("unknown-option");
    let run = repo.codebase(&["format", "--check", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("--fix"), "{run:?}");
}

#[test]
fn a_repository_without_a_format_adapter_gives_no_result() {
    let repo = Repo::new("no-adapter");
    repo.write(
        ".codebase/config.toml",
        "[intentions.lint.default]\nrust = \"rustfmt\"\n",
    );
    let run = repo.codebase(&["format", "--check"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("intentions.format"), "{run:?}");
}
