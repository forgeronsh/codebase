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
    /// The folder `.codebase` is in, where the command runs.
    root: PathBuf,
    /// The folder git's repository is in: `root`, or a folder above it.
    top: PathBuf,
}

impl Repo {
    fn new(test: &str) -> Self {
        Self::in_folder(test, None)
    }

    /// The fixture in `folder` of the git repository, when there is one: the repository is above
    /// the folder `.codebase` is in.
    fn in_folder(test: &str, folder: Option<&str>) -> Self {
        let top = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("format")
            .join(test);
        if top.exists() {
            fs::remove_dir_all(&top).unwrap();
        }
        let root = folder.map_or_else(|| top.clone(), |folder| top.join(folder));
        copy_tree(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/format"),
            &root,
        );
        git(&top, &["init", "-q", "-b", "main"]);
        Self { root, top }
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
fn a_file_that_asks_rustfmt_to_skip_it_does_not_make_the_check_unusable() {
    let repo = Repo::new("skip-attribute");
    repo.write("src/skipped.rs", "#![rustfmt::skip]\npub fn   a( ){ }\n");
    let run = repo.codebase(&["format", "--check", "--json"]);
    // The fixture's unformatted file is reported, the skipped one is not, and the run is usable.
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = run.document();
    assert_eq!(document["failed"].as_array().unwrap().len(), 0, "{run:?}");
    let paths: Vec<&str> = document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|finding| finding["location"]["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["src/unformatted.rs"], "{run:?}");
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

// `--staged`: the selection is what git has in its index, and a staged file that also has
// unstaged changes is checked and fixed as staged, its unstaged part set aside meanwhile.

/// Another file rustfmt would change. No module declares it, so rustfmt reads it only when it is
/// given.
const OTHER: &str = "pub fn other(a:i32)->i32{a}\n";

/// Lines a person added to a file after staging it. They come after the last line of the
/// fixture, so rustfmt's changes are not next to them.
const UNSTAGED_TAIL: &str = "\n// not staged\n";

impl Repo {
    fn git_output(&self, args: &[&str]) -> String {
        let mut git = Command::new("git");
        git.args(args).current_dir(&self.root);
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
            "GIT_OBJECT_DIRECTORY",
        ] {
            git.env_remove(name);
        }
        let output = git.output().unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn stage(&self, files: &[&str]) {
        let mut args = vec!["add", "--"];
        args.extend(files);
        self.git_output(&args);
    }

    /// What the index holds for `file`.
    fn staged(&self, file: &str) -> String {
        self.git_output(&["cat-file", "-p", &format!(":./{file}")])
    }

    /// The whole index: mode, blob and path of every entry.
    fn index(&self) -> String {
        self.git_output(&["ls-files", "-s"])
    }

    /// Whether a run left something set aside in git's folder.
    fn left_over(&self) -> bool {
        self.top.join(".git").join("codebase-staged").exists()
    }
}

#[test]
fn staged_check_reports_only_the_staged_file() {
    let repo = Repo::new("staged-check");
    repo.write("src/other.rs", OTHER);
    repo.stage(&["src/unformatted.rs"]);
    // Without the scope both files are findings, so the scope is what leaves one out.
    let whole = repo.codebase(&["format", "--check", "--json"]);
    assert_eq!(whole.code, Some(1), "{whole:?}");
    assert_eq!(
        whole.document()["diagnostics"].as_array().unwrap().len(),
        2,
        "{whole:?}"
    );
    for args in [
        ["format", "--staged", "--check", "--json"],
        ["format", "--check", "--json", "--staged"],
    ] {
        let run = repo.codebase(&args);
        assert_eq!(run.code, Some(1), "{run:?}");
        let document = run.document();
        let diagnostics = document["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1, "{run:?}");
        assert_eq!(diagnostics[0]["location"]["path"], "src/unformatted.rs");
        assert_eq!(document["summary"]["files_checked"], 1, "{run:?}");
        assert!(!run.stdout.contains("other.rs"), "{run:?}");
    }
    assert!(!repo.left_over());
}

#[test]
fn staged_fix_formats_and_stages_the_staged_file_and_leaves_the_unstaged_one_byte_identical() {
    let repo = Repo::new("staged-fix");
    let expected = formatted_by_rustfmt("staged-fix");
    repo.write("src/other.rs", OTHER);
    repo.stage(&["src/unformatted.rs"]);
    let run = repo.codebase(&["format", "--staged", "--fix"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(repo.read("src/unformatted.rs"), expected);
    // The fix is part of what will be committed.
    assert_eq!(repo.staged("src/unformatted.rs"), expected);
    assert_eq!(repo.read("src/other.rs").as_bytes(), OTHER.as_bytes());
    // Nothing else was staged.
    assert_eq!(
        repo.git_output(&["diff", "--cached", "--name-only"]).trim(),
        "src/unformatted.rs"
    );
    assert!(!repo.left_over());
}

#[test]
fn a_partly_staged_file_is_checked_as_staged_and_its_unstaged_part_comes_back_unchanged() {
    let repo = Repo::new("partly-check");
    // The commit would hold the formatted file; the working tree has gone back to unformatted text.
    repo.write("src/unformatted.rs", &formatted_by_rustfmt("partly-check"));
    repo.stage(&["src/unformatted.rs"]);
    repo.write("src/unformatted.rs", UNFORMATTED);
    let index = repo.index();
    // The working-tree copy is a finding, so a pass can only come from the staged content.
    let whole = repo.codebase(&["format", "--check"]);
    assert_eq!(whole.code, Some(1), "{whole:?}");
    let run = repo.codebase(&["format", "--staged", "--check"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
    assert_eq!(repo.index(), index);
    assert!(!repo.left_over());
}

#[test]
fn a_partly_staged_file_whose_staged_content_is_unformatted_is_a_finding_whatever_the_working_tree_holds()
 {
    let repo = Repo::new("partly-check-finding");
    let formatted = formatted_by_rustfmt("partly-check-finding");
    repo.stage(&["src/unformatted.rs"]);
    repo.write("src/unformatted.rs", &formatted);
    let index = repo.index();
    let run = repo.codebase(&["format", "--staged", "--check", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = run.document();
    assert_eq!(document["diagnostics"].as_array().unwrap().len(), 1);
    assert_eq!(repo.read("src/unformatted.rs"), formatted);
    assert_eq!(repo.index(), index);
    assert!(!repo.left_over());
}

#[test]
fn a_fix_of_a_partly_staged_file_is_staged_and_the_unstaged_part_comes_back_on_top_of_it() {
    let repo = Repo::new("partly-fix");
    let expected = formatted_by_rustfmt("partly-fix");
    repo.stage(&["src/unformatted.rs"]);
    repo.write(
        "src/unformatted.rs",
        &format!("{UNFORMATTED}{UNSTAGED_TAIL}"),
    );
    let run = repo.codebase(&["format", "--staged", "--fix"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    // The commit gets the staged content, formatted, and not a line the person did not stage.
    assert_eq!(repo.staged("src/unformatted.rs"), expected);
    // The working tree keeps the unstaged lines, on top of the fix.
    assert_eq!(
        repo.read("src/unformatted.rs"),
        format!("{expected}{UNSTAGED_TAIL}")
    );
    let unstaged = repo.git_output(&["diff", "--", "src/unformatted.rs"]);
    assert!(unstaged.contains("+// not staged"), "{unstaged}");
    assert!(!repo.left_over());
}

#[test]
fn a_partly_staged_file_that_needs_no_fix_gets_its_unstaged_part_back_byte_for_byte() {
    let repo = Repo::new("partly-noop");
    let formatted = formatted_by_rustfmt("partly-noop");
    repo.write("src/unformatted.rs", &formatted);
    repo.stage(&["src/unformatted.rs"]);
    // Unformatted, as the unstaged part may be: the run must not see it, so must not fix it.
    let unstaged = format!("{formatted}\npub fn extra( ) {{}}\n");
    repo.write("src/unformatted.rs", &unstaged);
    let index = repo.index();
    let run = repo.codebase(&["format", "--staged", "--fix"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(
        repo.read("src/unformatted.rs").as_bytes(),
        unstaged.as_bytes()
    );
    assert_eq!(repo.index(), index);
    assert!(!repo.left_over());
}

#[test]
fn a_fix_that_touches_the_lines_of_an_unstaged_change_exits_2_names_the_file_and_changes_nothing() {
    let repo = Repo::new("partly-conflict");
    repo.stage(&["src/unformatted.rs"]);
    // The unstaged change is on the line rustfmt rewrites.
    let edited = UNFORMATTED.replacen(
        "pub fn add(a:i32,b:i32)->i32{",
        "pub fn add(a:i32,b:i32,c:i32)->i32{",
        1,
    );
    assert_ne!(edited, UNFORMATTED);
    repo.write("src/unformatted.rs", &edited);
    let index = repo.index();
    let run = repo.codebase(&["format", "--staged", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("src/unformatted.rs"), "{run:?}");
    // The unstaged change is where it was, byte for byte, and nothing was staged.
    assert_eq!(
        repo.read("src/unformatted.rs").as_bytes(),
        edited.as_bytes()
    );
    assert_eq!(repo.index(), index);
    assert!(!repo.left_over());
}

#[test]
fn a_run_that_ends_with_a_failed_provider_still_restores_the_unstaged_part() {
    let repo = Repo::new("partly-failed");
    repo.write("src/broken.rs", "fn broken( {\n");
    repo.stage(&["src/unformatted.rs", "src/broken.rs"]);
    let edited = format!("{UNFORMATTED}{UNSTAGED_TAIL}");
    repo.write("src/unformatted.rs", &edited);
    let index = repo.index();
    for mode in ["--check", "--fix"] {
        let run = repo.codebase(&["format", "--staged", mode, "--json"]);
        assert_eq!(run.code, Some(2), "{mode}: {run:?}");
        assert_eq!(
            repo.read("src/unformatted.rs").as_bytes(),
            edited.as_bytes()
        );
        assert_eq!(repo.index(), index, "{mode}");
        assert!(!repo.left_over(), "{mode}");
    }
}

#[test]
fn a_refusal_after_the_unstaged_part_was_set_aside_still_restores_it() {
    // The staged `lib.rs` declares modules the selection leaves out, and rustfmt would rewrite
    // the unformatted one: the fix refuses, after the unstaged part of `lib.rs` was set aside.
    let repo = Repo::new("partly-refused");
    repo.stage(&["src/lib.rs"]);
    let edited = format!("{}// not staged\n", repo.read("src/lib.rs"));
    repo.write("src/lib.rs", &edited);
    let index = repo.index();
    let run = repo.codebase(&["format", "--staged", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("not in the selection"), "{run:?}");
    assert_eq!(repo.read("src/lib.rs").as_bytes(), edited.as_bytes());
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
    assert_eq!(repo.index(), index);
    assert!(!repo.left_over());
}

#[test]
fn with_nothing_staged_the_run_passes_and_starts_no_provider() {
    let repo = Repo::new("nothing-staged");
    repo.write("src/other.rs", OTHER);
    // A provider that cannot be found would make the run exit 2: a pass shows none was started.
    adapter_with(&repo, |text| {
        text.replace(
            "executable = \"rustfmt\"",
            "executable = \"no-such-formatter\"",
        )
    });
    for mode in ["--check", "--fix"] {
        let run = repo.codebase(&["format", "--staged", mode, "--json"]);
        assert_eq!(run.code, Some(0), "{mode}: {run:?}");
        let document = run.document();
        assert_eq!(document["ok"], true, "{mode}");
        assert_eq!(document["failed"].as_array().unwrap().len(), 0, "{mode}");
        assert_eq!(document["diagnostics"].as_array().unwrap().len(), 0);
        assert_eq!(document["summary"]["files_checked"], 0, "{mode}");
    }
    assert_eq!(repo.read("src/other.rs"), OTHER);
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED);
}

#[test]
fn an_adapter_that_cannot_be_limited_to_the_staged_files_gives_exit_2_before_anything_is_set_aside()
{
    let repo = Repo::new("staged-workspace");
    adapter_with(&repo, |text| {
        text.replace("\"check\", \"fix\", \"files\", ", "\"check\", \"fix\", ")
            .replace("scope = \"files\"\n", "")
            .replace(", \"--\", \"{files}\"]", "]")
            .replace(
                "executable = \"rustfmt\"",
                "executable = \"no-such-formatter\"",
            )
    });
    repo.stage(&["src/unformatted.rs"]);
    let edited = format!("{UNFORMATTED}{UNSTAGED_TAIL}");
    repo.write("src/unformatted.rs", &edited);
    for mode in ["--check", "--fix"] {
        let run = repo.codebase(&["format", "--staged", mode]);
        assert_eq!(run.code, Some(2), "{mode}: {run:?}");
        assert!(run.stdout.is_empty(), "{mode}: {run:?}");
        assert!(run.stderr.contains("`rustfmt`"), "{mode}: {run:?}");
        assert!(run.stderr.contains("workspace"), "{mode}: {run:?}");
        assert!(run.stderr.contains("--staged"), "{mode}: {run:?}");
        assert!(!run.stderr.contains("cannot be found"), "{mode}: {run:?}");
    }
    assert_eq!(
        repo.read("src/unformatted.rs").as_bytes(),
        edited.as_bytes()
    );
    assert!(!repo.left_over());
}

#[test]
fn a_run_refuses_to_start_over_what_an_earlier_run_left_set_aside() {
    let repo = Repo::new("left-over");
    repo.stage(&["src/unformatted.rs"]);
    let edited = format!("{UNFORMATTED}{UNSTAGED_TAIL}");
    repo.write("src/unformatted.rs", &edited);
    let left = repo.top.join(".git").join("codebase-staged");
    fs::create_dir_all(left.join("worktree").join("src")).unwrap();
    let copy = left.join("worktree").join("src").join("unformatted.rs");
    fs::write(&copy, "an earlier run's copy\n").unwrap();
    for mode in ["--check", "--fix"] {
        let run = repo.codebase(&["format", "--staged", mode]);
        assert_eq!(run.code, Some(2), "{mode}: {run:?}");
        assert!(run.stdout.is_empty(), "{mode}: {run:?}");
        assert!(run.stderr.contains("codebase-staged"), "{mode}: {run:?}");
        assert_eq!(
            repo.read("src/unformatted.rs").as_bytes(),
            edited.as_bytes()
        );
        // What the earlier run left is not touched: it may be the only copy.
        assert_eq!(
            fs::read_to_string(&copy).unwrap(),
            "an earlier run's copy\n"
        );
    }
}

#[test]
fn staged_files_of_a_repository_above_the_folder_are_the_folder_s_only() {
    let repo = Repo::in_folder("staged-folder", Some("project"));
    let expected = formatted_by_rustfmt("staged-folder");
    fs::write(repo.top.join("outside.rs"), OTHER).unwrap();
    repo.stage(&["src/unformatted.rs", "../outside.rs"]);
    repo.write(
        "src/unformatted.rs",
        &format!("{UNFORMATTED}{UNSTAGED_TAIL}"),
    );
    let run = repo.codebase(&["format", "--staged", "--check", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = run.document();
    let diagnostics = document["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{run:?}");
    assert_eq!(diagnostics[0]["location"]["path"], "src/unformatted.rs");
    let run = repo.codebase(&["format", "--staged", "--fix"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(repo.staged("src/unformatted.rs"), expected);
    assert_eq!(
        repo.read("src/unformatted.rs"),
        format!("{expected}{UNSTAGED_TAIL}")
    );
    // The file staged outside the folder is not the folder's: not fixed, still as staged.
    assert_eq!(
        fs::read_to_string(repo.top.join("outside.rs")).unwrap(),
        OTHER
    );
    assert!(!repo.left_over());
}

#[test]
fn format_without_a_mode_still_needs_one_with_staged_and_lint_has_no_staged_scope() {
    let repo = Repo::new("staged-usage");
    let run = repo.codebase(&["format", "--staged"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("--check"), "{run:?}");
    // The staged scope of lint is another ticket: lint still refuses the option.
    let lint = repo.codebase(&["lint", "--staged"]);
    assert_eq!(lint.code, Some(2), "{lint:?}");
    assert!(lint.stderr.contains("--staged"), "{lint:?}");
}

/// A `--staged --check` of a repository whose staged file also has unstaged changes, started with
/// a provider that says it started and then waits for much longer than a test does. Returns once
/// the provider has started, that is, once the unstaged part is set aside. Unix only: the
/// provider is a shell.
#[cfg(unix)]
fn a_run_waiting_in_its_provider(repo: &Repo, label: &str) -> std::process::Child {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    repo.write(
        ".codebase/adapters/rustfmt.toml",
        "name = \"rustfmt\"\nprovider = \"rustfmt\"\nexecutable = \"sh\"\n\n\
         [intentions.format]\noutput = \"rustfmt-diff\"\n\
         capabilities = [\"check\", \"files\", \"position\"]\nscope = \"files\"\n\
         check = [\"-c\", \": > started; exec sleep 60\", \"sh\", \"--\", \"{files}\"]\n\
         languages = [\"rust\"]\n",
    );
    let mut child = Command::new(env!("CARGO_BIN_EXE_codebase"))
        .args(["format", "--staged", "--check"])
        .current_dir(&repo.root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let limit = Instant::now() + Duration::from_secs(60);
    let started = repo.root.join("started");
    while !started.exists() {
        // A run that ends before its provider started has nothing to interrupt.
        assert!(child.try_wait().unwrap().is_none(), "{label}: ended early");
        assert!(
            Instant::now() < limit,
            "{label}: the provider did not start"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // By now the unstaged part is set aside: the file holds the staged content only.
    assert_eq!(repo.read("src/unformatted.rs"), UNFORMATTED, "{label}");
    child
}

/// Sends `signal` to the run and waits for it to end.
#[cfg(unix)]
fn signal_and_wait(child: &mut std::process::Child, signal: &str) -> std::process::ExitStatus {
    use std::time::{Duration, Instant};

    let sent = Command::new("kill")
        .arg(format!("-{signal}"))
        .arg(child.id().to_string())
        .status()
        .unwrap();
    assert!(sent.success());
    let limit = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if Instant::now() >= limit {
            child.kill().unwrap();
            panic!("{signal}: the run did not end after the signal");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Signals reach the process by `kill`, and the provider is a shell: Unix only. The restore on
/// failure is the same code on every platform and is held by the tests above.
#[cfg(unix)]
#[test]
fn an_interrupted_run_restores_the_unstaged_part() {
    for signal in ["INT", "TERM"] {
        let repo = Repo::new(&format!("interrupted-{}", signal.to_lowercase()));
        repo.stage(&["src/unformatted.rs"]);
        let edited = format!("{UNFORMATTED}{UNSTAGED_TAIL}");
        repo.write("src/unformatted.rs", &edited);
        let index = repo.index();
        let mut child = a_run_waiting_in_its_provider(&repo, signal);
        let status = signal_and_wait(&mut child, signal);
        assert_eq!(status.code(), Some(2), "{signal}");
        assert_eq!(
            repo.read("src/unformatted.rs").as_bytes(),
            edited.as_bytes()
        );
        assert_eq!(repo.index(), index, "{signal}");
        assert!(!repo.left_over(), "{signal}");
    }
}

#[cfg(unix)]
#[test]
fn a_killed_run_leaves_the_unstaged_part_recoverable_and_the_next_run_refuses_to_overwrite_it() {
    let repo = Repo::new("killed");
    repo.stage(&["src/unformatted.rs"]);
    let edited = format!("{UNFORMATTED}{UNSTAGED_TAIL}");
    repo.write("src/unformatted.rs", &edited);
    let mut child = a_run_waiting_in_its_provider(&repo, "KILL");
    let status = signal_and_wait(&mut child, "KILL");
    assert_eq!(status.code(), None, "ended by the signal");
    // Nothing could be put back, so the folder holds the only copy, at the repository's path.
    assert!(repo.left_over());
    let copy = repo
        .top
        .join(".git/codebase-staged/worktree/src/unformatted.rs");
    assert_eq!(fs::read_to_string(&copy).unwrap(), edited);
    // The next run says so and touches nothing, so the copy is not overwritten.
    let run = repo.codebase(&["format", "--staged", "--check"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("codebase-staged"), "{run:?}");
    assert_eq!(fs::read_to_string(&copy).unwrap(), edited);
    // The recovery the message gives works.
    fs::copy(&copy, repo.root.join("src/unformatted.rs")).unwrap();
    fs::remove_dir_all(repo.top.join(".git/codebase-staged")).unwrap();
    assert_eq!(repo.read("src/unformatted.rs"), edited);
    // With the real provider again, the run goes through.
    repo.write(
        ".codebase/adapters/rustfmt.toml",
        include_str!("fixtures/format/.codebase/adapters/rustfmt.toml"),
    );
    let again = repo.codebase(&["format", "--staged", "--check"]);
    assert_eq!(again.code, Some(1), "{again:?}");
    assert_eq!(repo.read("src/unformatted.rs"), edited);
}

#[test]
fn a_fix_that_does_not_end_normally_stages_nothing_and_restores_the_unstaged_part() {
    let repo = Repo::new("partly-fix-fails");
    // `rustfmt --check` as the fix ends with code 1 and writes nothing.
    adapter_with(&repo, |text| {
        text.replace("fix = [\"--\"]", "fix = [\"--check\", \"--\"]")
    });
    repo.stage(&["src/unformatted.rs"]);
    let edited = format!("{UNFORMATTED}{UNSTAGED_TAIL}");
    repo.write("src/unformatted.rs", &edited);
    let index = repo.index();
    let run = repo.codebase(&["format", "--staged", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert_eq!(
        repo.read("src/unformatted.rs").as_bytes(),
        edited.as_bytes()
    );
    assert_eq!(repo.index(), index);
    assert!(!repo.left_over());
}

#[test]
fn a_conflict_in_one_file_leaves_the_fix_of_another_staged_and_merged() {
    let repo = Repo::new("partly-conflict-and-clean");
    let reference = Repo::new("partly-conflict-and-clean-reference");
    // Lines apart from the one rustfmt rewrites: a change on the next line would conflict too.
    let other = format!("{OTHER}\npub fn tidy() {{}}\n");
    reference.write("src/other.rs", &other);
    reference.format_with_rustfmt(&["src/other.rs"]);
    let other_formatted = reference.read("src/other.rs");
    repo.write("src/other.rs", &other);
    repo.stage(&["src/other.rs", "src/unformatted.rs"]);
    repo.write("src/other.rs", &format!("{other}{UNSTAGED_TAIL}"));
    let conflicting = UNFORMATTED.replacen(
        "pub fn add(a:i32,b:i32)->i32{",
        "pub fn add(a:i32,b:i32,c:i32)->i32{",
        1,
    );
    repo.write("src/unformatted.rs", &conflicting);
    let run = repo.codebase(&["format", "--staged", "--fix"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("src/unformatted.rs"), "{run:?}");
    assert!(!run.stderr.contains("src/other.rs"), "{run:?}");
    // The file that did not conflict: fixed and staged, with the unstaged lines on top.
    assert_eq!(repo.staged("src/other.rs"), other_formatted);
    assert_eq!(
        repo.read("src/other.rs"),
        format!("{other_formatted}{UNSTAGED_TAIL}")
    );
    // The one that did: as the person left it, and still staged as it was.
    assert_eq!(repo.read("src/unformatted.rs"), conflicting);
    assert_eq!(repo.staged("src/unformatted.rs"), UNFORMATTED);
    assert!(!repo.left_over());
}

#[cfg(unix)]
#[test]
fn a_file_put_back_keeps_the_permissions_it_had() {
    use std::os::unix::fs::PermissionsExt;

    let repo = Repo::new("partly-permissions");
    repo.stage(&["src/unformatted.rs"]);
    let edited = format!("{UNFORMATTED}{UNSTAGED_TAIL}");
    repo.write("src/unformatted.rs", &edited);
    let path = repo.root.join("src/unformatted.rs");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    for mode in ["--check", "--fix"] {
        let run = repo.codebase(&["format", "--staged", mode]);
        assert_ne!(run.code, Some(2), "{mode}: {run:?}");
        let permissions = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(permissions, 0o755, "{mode}");
        assert!(repo.read("src/unformatted.rs").contains("// not staged"));
    }
}

#[test]
fn a_partly_staged_file_whose_name_has_spaces_and_accents_is_handled_like_any_other() {
    let repo = Repo::new("partly-odd-name");
    let name = "src/h\u{e9}llo w\u{f6}rld.rs";
    let reference = Repo::new("partly-odd-name-reference");
    reference.write("src/other.rs", OTHER);
    reference.format_with_rustfmt(&["src/other.rs"]);
    let formatted = reference.read("src/other.rs");
    repo.write(name, &format!("{OTHER}\npub fn tidy() {{}}\n"));
    repo.stage(&[name]);
    let edited = format!("{OTHER}\npub fn tidy() {{}}\n{UNSTAGED_TAIL}");
    repo.write(name, &edited);
    let run = repo.codebase(&["format", "--staged", "--fix"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(
        repo.staged(name),
        format!("{formatted}\npub fn tidy() {{}}\n")
    );
    assert_eq!(
        repo.read(name),
        format!("{formatted}\npub fn tidy() {{}}\n{UNSTAGED_TAIL}")
    );
    assert!(!repo.left_over());
}

/// A staged symlink whose working-tree entry the person replaced by a regular file, and a target
/// that may have an unstaged edit of its own: whatever the mode, neither is lost, and nothing is
/// written through the link.
#[cfg(unix)]
#[test]
fn a_staged_symlink_replaced_by_an_unstaged_regular_file_is_left_as_the_person_left_it() {
    use std::os::unix::fs::symlink;

    for edited_target in [false, true] {
        for mode in ["--check", "--fix"] {
            let repo = Repo::new(&format!("symlink-{edited_target}-{}", &mode[2..]));
            let target = "pub fn target() {}\n";
            repo.write("src/target.rs", target);
            symlink("target.rs", repo.root.join("src/link.rs")).unwrap();
            repo.stage(&["src/target.rs", "src/link.rs"]);
            fs::remove_file(repo.root.join("src/link.rs")).unwrap();
            let mine = "// my own file, not staged\npub fn mine() {}\n";
            repo.write("src/link.rs", mine);
            let target_now = if edited_target {
                format!("{target}{UNSTAGED_TAIL}")
            } else {
                target.to_owned()
            };
            repo.write("src/target.rs", &target_now);
            let index = repo.index();
            let run = repo.codebase(&["format", "--staged", mode]);
            let label = format!("{mode}, edited target {edited_target}: {run:?}");
            let meta = fs::symlink_metadata(repo.root.join("src/link.rs")).unwrap();
            assert!(!meta.file_type().is_symlink(), "{label}");
            assert_eq!(repo.read("src/link.rs"), mine, "{label}");
            assert_eq!(repo.read("src/target.rs"), target_now, "{label}");
            assert_eq!(repo.index(), index, "{label}");
            assert!(!repo.left_over(), "{label}");
        }
    }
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

#[cfg(unix)]
#[test]
fn a_file_written_by_someone_else_during_a_staged_check_is_kept_and_the_run_exits_2() {
    // While a file is set aside, the working tree holds the staged content. Another writer (here
    // the provider itself) changes it during a check: putting the unstaged part back would
    // overwrite that change, so the file is left as it is, the run exits 2 naming it, and the
    // person's own bytes stay recoverable in git's folder.
    let repo = Repo::new("other-writer");
    repo.stage(&["src/unformatted.rs"]);
    let edited = format!("{UNFORMATTED}{UNSTAGED_TAIL}");
    repo.write("src/unformatted.rs", &edited);
    repo.write(
        ".codebase/adapters/rustfmt.toml",
        "name = \"rustfmt\"\nprovider = \"rustfmt\"\nexecutable = \"sh\"\n\n\
         [intentions.format]\noutput = \"rustfmt-diff\"\n\
         capabilities = [\"check\", \"files\", \"position\"]\nscope = \"files\"\n\
         check = [\"-c\", \"echo '// another writer' >> src/unformatted.rs; printf 'Formatting %s/src/unformatted.rs\\\\nSpent 0.000 secs in the parsing phase, and 0.000 secs in the formatting phase\\\\n' \\\"$(pwd -P)\\\"\", \"sh\", \"--\", \"{files}\"]\n\
         languages = [\"rust\"]\n",
    );
    let index = repo.index();
    let run = repo.codebase(&["format", "--staged", "--check"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("src/unformatted.rs"), "{run:?}");
    // The other writer's change is still there, and so is the person's copy.
    assert!(
        repo.read("src/unformatted.rs")
            .contains("// another writer"),
        "{run:?}"
    );
    let kept = fs::read_to_string(
        repo.top
            .join(".git/codebase-staged/worktree/src/unformatted.rs"),
    )
    .unwrap();
    assert_eq!(kept, edited);
    assert_eq!(repo.index(), index);
}

#[cfg(unix)]
#[test]
fn a_file_already_put_back_has_no_copy_left_for_the_recovery_by_hand() {
    // Two partly staged files; the provider writes to one of them during a check. The other is
    // put back normally: only the first keeps its copy in `worktree/`, so that `cp -R worktree/.
    // .` (the recovery the message gives) can never overwrite a file that is already done.
    let repo = Repo::new("recovery-copies");
    repo.write("src/other.rs", OTHER);
    repo.stage(&["src/unformatted.rs", "src/other.rs"]);
    let edited = format!("{UNFORMATTED}{UNSTAGED_TAIL}");
    repo.write("src/unformatted.rs", &edited);
    let other = format!("{OTHER}{UNSTAGED_TAIL}");
    repo.write("src/other.rs", &other);
    repo.write(
        ".codebase/adapters/rustfmt.toml",
        "name = \"rustfmt\"\nprovider = \"rustfmt\"\nexecutable = \"sh\"\n\n\
         [intentions.format]\noutput = \"rustfmt-diff\"\n\
         capabilities = [\"check\", \"files\", \"position\"]\nscope = \"files\"\n\
         check = [\"-c\", \"echo '// another writer' >> src/unformatted.rs; printf 'Formatting %s/src/unformatted.rs\\\\nSpent 0.000 secs in the parsing phase, and 0.000 secs in the formatting phase\\\\n' \\\"$(pwd -P)\\\"\", \"sh\", \"--\", \"{files}\"]\n\
         languages = [\"rust\"]\n",
    );
    let run = repo.codebase(&["format", "--staged", "--check"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert_eq!(repo.read("src/other.rs"), other, "{run:?}");
    let worktree = repo.top.join(".git/codebase-staged/worktree/src");
    assert!(worktree.join("unformatted.rs").exists(), "{run:?}");
    assert!(!worktree.join("other.rs").exists(), "{run:?}");
}

/// Installs a pre-commit hook that runs `codebase format --staged --fix`, as a person would.
#[cfg(unix)]
fn install_the_hook(repo: &Repo) {
    use std::os::unix::fs::PermissionsExt;
    let hook = repo.top.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    let script = format!(
        "#!/bin/sh\nexec '{}' format --staged --fix\n",
        env!("CARGO_BIN_EXE_codebase")
    );
    fs::write(&hook, script).unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
}

/// What a commit holds for `file`.
#[cfg(unix)]
fn committed(repo: &Repo, file: &str) -> String {
    repo.git_output(&["show", &format!("HEAD:{file}")])
}

#[cfg(unix)]
fn commit(repo: &Repo, extra: &[&str]) -> std::process::Output {
    let mut command = Command::new("git");
    command
        .args([
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "-m",
            "change",
        ])
        .args(extra)
        .current_dir(&repo.root);
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        command.env_remove(name);
    }
    command.output().unwrap()
}

#[cfg(unix)]
#[test]
fn git_commit_a_commits_the_formatted_content_of_the_index_git_gives_the_hook() {
    // `git commit -a` runs the hook with GIT_INDEX_FILE on a temporary index that holds what the
    // commit will contain: the run must read and fix that index, not the repository's own.
    let repo = Repo::new("commit-a");
    repo.commit_all("base");
    install_the_hook(&repo);
    repo.write("src/unformatted.rs", &format!("{UNFORMATTED}\n// edited\n"));
    let output = commit(&repo, &["-a"]);
    assert!(output.status.success(), "{output:?}");
    let content = committed(&repo, "src/unformatted.rs");
    assert!(
        content.contains("pub fn add(a: i32, b: i32) -> i32 {"),
        "the commit holds unformatted content: {content}"
    );
    assert!(content.contains("// edited"), "{content}");
    assert!(!repo.left_over());
}

#[cfg(unix)]
#[test]
fn git_commit_with_a_path_formats_that_path_only() {
    let repo = Repo::new("commit-path");
    repo.commit_all("base");
    install_the_hook(&repo);
    repo.write("src/unformatted.rs", &format!("{UNFORMATTED}\n// edited\n"));
    repo.write("src/other.rs", OTHER);
    repo.stage(&["src/other.rs"]);
    let output = commit(&repo, &["--", "src/unformatted.rs"]);
    assert!(output.status.success(), "{output:?}");
    assert!(committed(&repo, "src/unformatted.rs").contains("pub fn add(a: i32, b: i32) -> i32 {"));
    // The file that was staged and not part of this commit is still staged, as it was. (For the
    // committed path, git itself puts the content it staged before the hook back in the real
    // index; the commit and the working tree hold the fix.)
    assert!(
        repo.git_output(&["diff", "--cached", "--name-only"])
            .lines()
            .any(|name| name == "src/other.rs")
    );
    assert!(
        repo.read("src/unformatted.rs")
            .contains("pub fn add(a: i32, b: i32) -> i32 {")
    );
    assert_eq!(repo.staged("src/other.rs"), OTHER);
    assert!(!repo.left_over());
}
