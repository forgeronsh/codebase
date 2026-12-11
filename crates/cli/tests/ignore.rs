//! `.codebase/ignore.toml` end to end: the binary, a copy of the format fixture (rustfmt, one
//! unformatted file among three) and of the lint fixture (real clippy, three findings in one
//! file). One section per intention: what `[format]` leaves out, `format` does not check and
//! `lint` still does, and the reverse; `[all]` leaves a file out of both.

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

/// A copy of a fixture, a git repository whose files are not yet added.
struct Repo {
    root: PathBuf,
}

impl Repo {
    fn new(fixture: &str, test: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("ignore")
            .join(fixture)
            .join(test);
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        copy_tree(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(fixture),
            &root,
        );
        git(&root, &["init", "-q"]);
        Self { root }
    }

    fn format(test: &str) -> Self {
        Self::new("format", test)
    }

    fn lint(test: &str) -> Self {
        Self::new("lint-rust", test)
    }

    /// Writes `.codebase/ignore.toml`.
    fn ignore(&self, text: &str) {
        fs::write(self.root.join(".codebase/ignore.toml"), text).unwrap();
    }

    fn codebase(&self, args: &[&str]) -> Run {
        let output = Command::new(env!("CARGO_BIN_EXE_codebase"))
            .args(args)
            .current_dir(&self.root)
            .env("NO_COLOR", "1")
            .env_remove("FORCE_COLOR")
            .env_remove("CLICOLOR_FORCE")
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("CARGO_BUILD_TARGET_DIR")
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env_remove("RUSTC_WRAPPER")
            .env_remove("RUSTC_WORKSPACE_WRAPPER")
            .output()
            .unwrap();
        Run::from(output)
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

    /// The `skipped` entries as (path, reason).
    fn skipped(&self) -> Vec<(String, String)> {
        self.document()["skipped"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry["path"].as_str().unwrap().to_owned(),
                    entry["reason"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    fn files_checked(&self) -> u64 {
        self.document()["summary"]["files_checked"]
            .as_u64()
            .unwrap()
    }
}

fn pair(path: &str, reason: &str) -> (String, String) {
    (path.to_owned(), reason.to_owned())
}

#[test]
fn without_the_file_nothing_is_left_out() {
    let repo = Repo::format("no-file");
    let run = repo.codebase(&["format", "--check", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(run.skipped(), Vec::<(String, String)>::new(), "{run:?}");
    assert_eq!(run.files_checked(), 3, "{run:?}");
}

#[test]
fn a_file_of_the_format_section_is_not_checked_by_format_and_is_reported() {
    let repo = Repo::format("format-section");
    repo.ignore("[format]\npaths = [\"src/unformatted.rs\"]\n");
    let run = repo.codebase(&["format", "--check", "--json"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(
        run.skipped(),
        [pair("src/unformatted.rs", "ignored")],
        "{run:?}"
    );
    assert_eq!(run.files_checked(), 2, "{run:?}");
}

#[test]
fn the_terminal_view_says_what_was_left_out() {
    let repo = Repo::format("terminal");
    repo.ignore("[format]\npaths = [\"src/unformatted.rs\"]\n");
    let run = repo.codebase(&["format", "--check"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(run.stdout.contains("skipped, ignored: 1 file"), "{run:?}");
}

#[test]
fn the_lint_section_does_not_leave_a_file_out_of_format() {
    let repo = Repo::format("lint-section");
    repo.ignore("[lint]\npaths = [\"src/unformatted.rs\"]\n");
    let run = repo.codebase(&["format", "--check", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(run.skipped(), Vec::<(String, String)>::new(), "{run:?}");
    assert_eq!(run.files_checked(), 3, "{run:?}");
}

#[test]
fn the_all_section_leaves_a_file_out_of_format() {
    let repo = Repo::format("all-section");
    repo.ignore("[all]\npaths = [\"src/unformatted.rs\"]\n");
    let run = repo.codebase(&["format", "--check", "--json"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(
        run.skipped(),
        [pair("src/unformatted.rs", "ignored")],
        "{run:?}"
    );
}

#[test]
fn a_file_of_the_lint_section_is_not_linted_and_is_reported() {
    let repo = Repo::lint("lint-section");
    repo.ignore("[lint]\npaths = [\"src/lib.rs\"]\n");
    let run = repo.codebase(&["lint", "--json"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(run.skipped(), [pair("src/lib.rs", "ignored")], "{run:?}");
    assert_eq!(
        run.document()["diagnostics"].as_array().unwrap().len(),
        0,
        "{run:?}"
    );
}

#[test]
fn the_format_section_does_not_leave_a_file_out_of_lint() {
    let repo = Repo::lint("format-section");
    repo.ignore("[format]\npaths = [\"src/lib.rs\"]\n");
    let run = repo.codebase(&["lint", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(run.skipped(), Vec::<(String, String)>::new(), "{run:?}");
    assert_eq!(
        run.document()["diagnostics"].as_array().unwrap().len(),
        3,
        "{run:?}"
    );
}

#[test]
fn the_all_section_leaves_a_file_out_of_lint() {
    let repo = Repo::lint("all-section");
    repo.ignore("[all]\npaths = [\"src/\"]\n");
    let run = repo.codebase(&["lint", "--json"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(run.skipped(), [pair("src/lib.rs", "ignored")], "{run:?}");
}

#[test]
fn patterns_follow_gitignore_comments_folders_and_negation() {
    let repo = Repo::format("patterns");
    repo.ignore(
        "[format]\npaths = [\n  \"# a comment is not a pattern\",\n  \"\",\n  \"src/*.rs\",\n  \"!src/unformatted.rs\",\n]\n",
    );
    let run = repo.codebase(&["format", "--check", "--json"]);
    // The Rust files are left out, except the one the negation brings back (as in git, a path
    // cannot come back when its folder is left out, so the pattern is not `src/`).
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(
        run.skipped(),
        [
            pair("src/formatted.rs", "ignored"),
            pair("src/lib.rs", "ignored")
        ],
        "{run:?}"
    );
    assert_eq!(run.files_checked(), 1, "{run:?}");
}

#[test]
fn a_pattern_that_matches_nothing_changes_nothing() {
    let repo = Repo::format("no-match");
    repo.ignore("[all]\npaths = [\"nothing/here.rs\"]\n");
    let run = repo.codebase(&["format", "--check", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(run.skipped(), Vec::<(String, String)>::new(), "{run:?}");
    assert_eq!(run.files_checked(), 3, "{run:?}");
}

#[test]
fn an_unknown_section_is_refused_and_named() {
    let repo = Repo::format("unknown-section");
    repo.ignore("[secrets]\npaths = [\"src/\"]\n");
    let run = repo.codebase(&["format", "--check", "--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("ignore.toml"), "{run:?}");
    assert!(run.stderr.contains("secrets"), "{run:?}");
}

#[test]
fn a_malformed_file_is_refused_with_its_line() {
    let repo = Repo::format("malformed");
    repo.ignore("[format]\npaths = \"src/unformatted.rs\"\n");
    let run = repo.codebase(&["format", "--check", "--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("ignore.toml:2"), "{run:?}");
}
