//! `codebase secrets --staged` end to end: the binary, a temporary git repository whose index
//! holds a synthetic secret, and a stand-in for gitleaks (`examples/standin_gitleaks.rs`) that
//! the tests put first in `PATH` under the name `gitleaks`. No test touches the network.
//!
//! The planted value is built at run time, so that no source file holds it: the repository's own
//! secret scanner reads this file. Every run is given a `TMPDIR` of its own, which must be empty
//! when the run ends: the configuration Codebase writes for the scanner goes there.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

#[path = "../examples/support/sha256.rs"]
mod sha256;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The value the stand-in looks for, built here and nowhere written down.
fn planted() -> String {
    ["planted", "0f3a9c71", "b2e4d856", "c07a"].join("-")
}

fn standin() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let path = exe
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("examples")
        .join(format!("standin_gitleaks{}", std::env::consts::EXE_SUFFIX));
    assert!(
        path.is_file(),
        "{} is missing: the stand-ins are examples, built by `cargo test` \
         (or `cargo build -p codebase-cli --examples`)",
        path.display()
    );
    path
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

/// The folder of the `git` the tests run, found in the `PATH` as the system finds it, so that a
/// `PATH` made of the stand-in's folder and this one finds git and nothing else.
fn git_folder() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap();
    let name = format!("git{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&path)
        .find(|folder| folder.join(&name).is_file())
        .expect("git is on the PATH")
}

/// A temporary repository, with the folders a run needs beside it.
struct Repo {
    root: PathBuf,
    /// The folder with `gitleaks` in it, first in the `PATH` of a run.
    bin: PathBuf,
    /// The `TMPDIR` of a run.
    tmp: PathBuf,
    /// Where the stand-in records what it was given.
    record: PathBuf,
    value: String,
}

impl Repo {
    fn new(test: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("secrets")
            .join(test);
        if base.exists() {
            fs::remove_dir_all(&base).unwrap();
        }
        let root = base.join("repo");
        let bin = base.join("bin");
        let tmp = base.join("tmp");
        for folder in [&root, &bin, &tmp] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::copy(
            standin(),
            bin.join(format!("gitleaks{}", std::env::consts::EXE_SUFFIX)),
        )
        .unwrap();
        git(&root, &["init", "-q"]);
        Self {
            root,
            bin,
            tmp,
            record: base.join("record.txt"),
            value: planted(),
        }
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn stage(&self, path: &str) {
        git(&self.root, &["add", "--", path]);
    }

    /// A file staged with the planted value on its third line.
    fn stage_secret(&self, path: &str) {
        self.write(path, &format!("one\ntwo\ntoken = {}\nfour\n", self.value));
        self.stage(path);
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_codebase"));
        command
            .arg("secrets")
            .args(args)
            .current_dir(&self.root)
            // The stand-in's folder, then git's: the run finds nothing else, in particular no
            // gitleaks of the machine.
            .env(
                "PATH",
                std::env::join_paths([&self.bin, &git_folder()]).unwrap(),
            )
            .env("TMPDIR", &self.tmp)
            .env("TMP", &self.tmp)
            .env("TEMP", &self.tmp)
            .env("NO_COLOR", "1")
            .env("STANDIN_SECRET", &self.value)
            .env("STANDIN_RECORD", &self.record)
            .env_remove("FORCE_COLOR")
            .env_remove("CLICOLOR_FORCE");
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            command.env_remove(name);
        }
        command
    }

    fn run(&self, args: &[&str]) -> Run {
        self.run_with(args, &[])
    }

    fn run_with(&self, args: &[&str], env: &[(&str, &str)]) -> Run {
        let mut command = self.command(args);
        for (name, value) in env {
            command.env(name, value);
        }
        Run::from(command.output().unwrap())
    }

    /// What the stand-in was given: its arguments, then the text of its configuration.
    fn recorded(&self) -> (Vec<String>, String) {
        let (args, config, _) = self.recorded_all();
        (args, config)
    }

    /// The arguments, the configuration and the ignore file the stand-in was given.
    fn recorded_all(&self) -> (Vec<String>, String, String) {
        let text = fs::read_to_string(&self.record).unwrap();
        let (args, rest) = text.split_once("\n--- config\n").unwrap();
        let (config, ignore) = rest.split_once("\n--- ignore\n").unwrap();
        (
            args.lines().map(str::to_owned).collect(),
            config.to_owned(),
            ignore.to_owned(),
        )
    }

    /// Every file under the repository except `.git`, by path, with its bytes.
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let mut files = BTreeMap::new();
        collect(&self.root, "", &mut files);
        files
    }
}

fn collect(folder: &Path, prefix: &str, files: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if entry.file_type().unwrap().is_dir() {
            collect(&entry.path(), &relative, files);
        } else {
            files.insert(relative, fs::read(entry.path()).unwrap());
        }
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
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }
}

/// Asserts that `text` holds neither the planted value nor its sha256 in hex.
fn assert_clean(what: &str, text: &str, value: &str) {
    assert!(!text.contains(value), "{what} holds the value:\n{text}");
    let hash = sha256::hex(value.as_bytes());
    assert!(!text.contains(&hash), "{what} holds the hash:\n{text}");
}

fn json(run: &Run) -> serde_json::Value {
    serde_json::from_str(&run.stdout)
        .unwrap_or_else(|error| panic!("not JSON ({error}): {}\n{}", run.stdout, run.stderr))
}

// ---- the first acceptance check: a staged secret is reported by rule, file and line

#[test]
fn a_staged_secret_exits_1_and_is_reported_by_rule_file_and_line() {
    let repo = Repo::new("staged");
    repo.stage_secret("src/app.txt");
    let run = repo.run(&["--staged"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stdout.contains("standin-secret"), "{}", run.stdout);
    assert!(run.stdout.contains("src/app.txt:3"), "{}", run.stdout);
    assert!(run.stderr.is_empty(), "{}", run.stderr);
}

#[test]
fn the_json_document_gives_the_rule_the_file_and_the_line() {
    let repo = Repo::new("staged-json");
    repo.stage_secret("src/app.txt");
    repo.write("README.txt", "nothing here\n");
    repo.stage("README.txt");
    let run = repo.run(&["--staged", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = json(&run);
    assert_eq!(document["ok"], false);
    let findings = document["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{document}");
    let finding = &findings[0];
    assert_eq!(finding["rule"], "standin-secret");
    assert_eq!(finding["severity"], "error");
    assert_eq!(finding["location"]["path"], "src/app.txt");
    assert_eq!(finding["location"]["line"], 3);
    assert_eq!(document["summary"]["files_checked"], 2);
    assert!(document["failed"].as_array().unwrap().is_empty());
}

#[test]
fn a_clean_index_exits_0() {
    let repo = Repo::new("clean");
    repo.write("a.txt", "nothing\n");
    repo.stage("a.txt");
    let run = repo.run(&["--staged"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(!run.stdout.contains("standin-secret"), "{}", run.stdout);
    let document = json(&repo.run(&["--staged", "--json"]));
    assert_eq!(document["ok"], true);
    assert!(document["diagnostics"].as_array().unwrap().is_empty());
}

#[test]
fn nothing_staged_runs_no_scanner_and_passes() {
    let repo = Repo::new("nothing-staged");
    repo.write("a.txt", &format!("token = {}\n", repo.value));
    let run = repo.run(&["--staged"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(!repo.record.exists(), "the scanner ran with nothing staged");
}

#[test]
fn a_secret_is_found_from_a_subfolder_with_the_path_from_the_root() {
    let repo = Repo::new("subfolder");
    repo.stage_secret("deep/er/file.txt");
    let mut command = repo.command(&["--staged", "--json"]);
    command.current_dir(repo.root.join("deep/er"));
    let run = Run::from(command.output().unwrap());
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(
        json(&run)["diagnostics"][0]["location"]["path"],
        "deep/er/file.txt"
    );
}

// ---- the second: neither the value nor its hash, whatever the scanner prints

#[test]
fn nothing_holds_the_value_or_its_hash_even_when_the_scanner_prints_it_unredacted() {
    let hostile: [&[(&str, &str)]; 3] = [
        &[("STANDIN_UNREDACTED", "1")],
        &[("STANDIN_UNREDACTED", "1"), ("STANDIN_MODE", "chatty")],
        &[],
    ];
    for env in hostile {
        for args in [&["--staged"][..], &["--staged", "--json"][..]] {
            let repo = Repo::new("never-the-value");
            repo.stage_secret("src/app.txt");
            let before = repo.files();
            let run = repo.run_with(args, env);
            assert_eq!(run.code, Some(1), "{env:?} {args:?}: {run:?}");
            assert_clean("stdout", &run.stdout, &repo.value);
            assert_clean("stderr", &run.stderr, &repo.value);
            // The files of the run: nothing was added or changed in the repository, nothing is
            // left in the temporary folder, and what the stand-in recorded of its arguments and
            // configuration holds neither.
            assert_eq!(
                repo.files(),
                before,
                "{env:?}: the run wrote in the repository"
            );
            assert_eq!(
                fs::read_dir(&repo.tmp).unwrap().count(),
                0,
                "a file was left"
            );
            assert_clean(
                "the recorded arguments and configuration",
                &fs::read_to_string(&repo.record).unwrap(),
                &repo.value,
            );
        }
    }
}

#[test]
fn the_unredacted_stand_in_really_prints_the_value_when_nothing_stops_it() {
    // The control of the test above: run on its own, without Codebase's redaction flag, the
    // stand-in does print the value and its hash, so that the absence above means something.
    let repo = Repo::new("control");
    repo.stage_secret("src/app.txt");
    let output = Command::new(standin())
        .args(["git", "--staged"])
        .current_dir(&repo.root)
        .env("STANDIN_SECRET", &repo.value)
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains(&repo.value), "{stdout}");
    assert!(
        stdout.contains(&sha256::hex(repo.value.as_bytes())),
        "{stdout}"
    );
}

#[test]
fn a_scanner_that_fails_is_a_failure_that_does_not_repeat_its_stderr() {
    let repo = Repo::new("fails");
    repo.stage_secret("src/app.txt");
    for args in [&["--staged"][..], &["--staged", "--json"][..]] {
        let run = repo.run_with(args, &[("STANDIN_MODE", "fail")]);
        assert_eq!(run.code, Some(2), "{run:?}");
        assert_clean("stdout", &run.stdout, &repo.value);
        assert_clean("stderr", &run.stderr, &repo.value);
        assert!(run.stderr.contains("gitleaks"), "{}", run.stderr);
        assert!(run.stderr.contains("exited with code 3"), "{}", run.stderr);
        assert_eq!(
            fs::read_dir(&repo.tmp).unwrap().count(),
            0,
            "a file was left"
        );
    }
}

// ---- the third: the configuration is Codebase's, the redaction is on

#[test]
fn the_scanner_gets_a_configuration_written_by_codebase_and_the_redaction_flag() {
    let repo = Repo::new("arguments");
    repo.stage_secret("src/app.txt");
    let run = repo.run(&["--staged"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let (args, config) = repo.recorded();
    assert_eq!(args.first().map(String::as_str), Some("git"));
    for wanted in [
        "--staged",
        "--redact=100",
        "--ignore-gitleaks-allow",
        "--report-format=json",
        "--report-path=-",
    ] {
        assert!(args.iter().any(|arg| arg == wanted), "{wanted}: {args:?}");
    }
    let at = args.iter().position(|arg| arg == "--config").unwrap();
    let path = PathBuf::from(&args[at + 1]);
    assert!(
        path.starts_with(&repo.tmp),
        "the configuration is written in the temporary folder, not in the repository: {path:?}"
    );
    assert!(!path.starts_with(&repo.root), "{path:?}");
    assert!(config.contains("useDefault = true"), "{config}");
    assert!(!config.contains("allowlist"), "{config}");
    // The file is Codebase's own, and it is gone when the run ends.
    assert!(!path.exists(), "{path:?} was left");
}

#[test]
fn a_gitleaks_toml_that_allowlists_the_file_changes_nothing() {
    // The control first: the stand-in, given no configuration, takes the repository's, as
    // gitleaks does, and finds nothing.
    let repo = Repo::new("own-config");
    repo.stage_secret("src/app.txt");
    repo.write(".gitleaks.toml", "[allowlist]\npaths = [\"src/app.txt\"]\n");
    repo.stage(".gitleaks.toml");
    let control = Command::new(standin())
        .args(["git", "--staged"])
        .current_dir(&repo.root)
        .env("STANDIN_SECRET", &repo.value)
        .output()
        .unwrap();
    assert_eq!(
        control.status.code(),
        Some(0),
        "the control does not exclude the file"
    );

    let without = Repo::new("own-config-without");
    without.stage_secret("src/app.txt");
    let plain = without.run(&["--staged", "--json"]);
    let run = repo.run(&["--staged", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let finding = |run: &Run| json(run)["diagnostics"].clone();
    assert_eq!(finding(&run), finding(&plain));
    let (args, config) = repo.recorded();
    assert!(args.iter().any(|arg| arg == "--config"), "{args:?}");
    assert!(!config.contains("src/app.txt"), "{config}");
}

#[test]
fn a_gitleaks_allow_comment_hides_nothing() {
    let repo = Repo::new("allow-comment");
    repo.write(
        "src/app.txt",
        &format!("one\ntoken = {} # gitleaks:allow\n", repo.value),
    );
    repo.stage("src/app.txt");
    let run = repo.run(&["--staged", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(json(&run)["diagnostics"][0]["location"]["line"], 2);
}

// ---- the fourth: the index, never the working tree

#[test]
fn a_secret_in_the_working_tree_but_not_staged_is_not_reported() {
    let repo = Repo::new("not-staged");
    repo.write("staged.txt", "clean\n");
    repo.stage("staged.txt");
    // Never added.
    repo.write("untracked.txt", &format!("token = {}\n", repo.value));
    // Staged clean, then edited.
    repo.write("edited.txt", "clean\n");
    repo.stage("edited.txt");
    repo.write("edited.txt", &format!("clean\ntoken = {}\n", repo.value));
    let run = repo.run(&["--staged", "--json"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    let document = json(&run);
    assert!(document["diagnostics"].as_array().unwrap().is_empty());
    assert_eq!(document["summary"]["files_checked"], 2);
}

#[test]
fn what_is_staged_is_scanned_even_when_the_working_tree_no_longer_holds_it() {
    let repo = Repo::new("staged-then-removed");
    repo.stage_secret("src/app.txt");
    repo.write("src/app.txt", "clean now\n");
    let run = repo.run(&["--staged", "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(json(&run)["diagnostics"][0]["location"]["line"], 3);
}

/// A git hook is given the index as a path relative to the work tree (`.git/index` at a plain
/// `git commit`), and the scanner runs git in the source it is told to scan, which is not the work
/// tree: the path must reach it as it is for git, or the index it looks for is not there and
/// nothing is staged as far as it can see (CB-90).
#[test]
fn an_index_named_by_a_relative_path_is_the_one_scanned() {
    let repo = Repo::new("relative-index");
    repo.stage_secret("src/app.txt");
    for env in [
        &[("GIT_INDEX_FILE", ".git/index")][..],
        &[("GIT_INDEX_FILE", ".git/index"), ("GIT_DIR", ".git")],
        &[
            ("GIT_INDEX_FILE", ".git/index"),
            ("GIT_DIR", ".git"),
            ("GIT_WORK_TREE", "."),
        ],
    ] {
        let run = repo.run_with(&["--staged"], env);
        assert_eq!(run.code, Some(1), "{env:?}: {run:?}");
        assert!(
            run.stdout.contains("src/app.txt:3"),
            "{env:?}: {}",
            run.stdout
        );
        assert_clean("stdout", &run.stdout, &repo.value);
        assert_clean("stderr", &run.stderr, &repo.value);
    }
}

/// Once git knows the work tree (`GIT_WORK_TREE`, `git --work-tree`, or `core.worktree` in the
/// configuration), the pathspec `.` that gitleaks gives its `git diff --staged` from inside the
/// git directory, where it runs, no longer holds the staged files: the diff is empty and the scan
/// ends with "no findings". The scanner is therefore given an environment of its own for where
/// the repository is, whatever the caller's says (CB-90, round 2).
#[test]
fn a_known_work_tree_does_not_empty_what_the_scanner_sees() {
    let repo = Repo::new("known-work-tree");
    repo.stage_secret("src/app.txt");
    let root = repo.root.to_str().unwrap().to_owned();
    for env in [
        vec![("GIT_WORK_TREE", root.as_str())],
        vec![("GIT_WORK_TREE", ".")],
        vec![("GIT_DIR", ".git"), ("GIT_WORK_TREE", ".")],
        vec![("GIT_DIR", ".git"), ("GIT_WORK_TREE", root.as_str())],
        vec![
            ("GIT_DIR", ".git"),
            ("GIT_WORK_TREE", "."),
            ("GIT_INDEX_FILE", ".git/index"),
        ],
    ] {
        let run = repo.run_with(&["--staged"], &env);
        assert_eq!(run.code, Some(1), "{env:?}: {run:?}");
        assert!(
            run.stdout.contains("src/app.txt:3"),
            "{env:?}: {}",
            run.stdout
        );
        assert_clean("stdout", &run.stdout, &repo.value);
        assert_clean("stderr", &run.stderr, &repo.value);
    }
}

#[test]
fn core_worktree_in_the_configuration_does_not_empty_what_the_scanner_sees() {
    let repo = Repo::new("core-worktree");
    repo.stage_secret("src/app.txt");
    git(
        &repo.root,
        &["config", "core.worktree", repo.root.to_str().unwrap()],
    );
    let run = repo.run(&["--staged"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stdout.contains("src/app.txt:3"), "{}", run.stdout);
    assert_clean("stdout", &run.stdout, &repo.value);
    assert_clean("stderr", &run.stderr, &repo.value);
}

#[test]
fn with_a_known_work_tree_the_repository_still_hides_nothing_from_the_scanner() {
    let repo = Repo::new("known-work-tree-hides");
    repo.stage_secret("src/app.txt");
    repo.write(".gitleaksignore", &format!("{FINGERPRINT}\n"));
    repo.stage(".gitleaksignore");
    repo.write(
        ".gitleaks.toml",
        "[allowlist]\npaths = ['''src/app.txt''']\n",
    );
    repo.stage(".gitleaks.toml");
    let run = repo.run_with(
        &["--staged", "--json"],
        &[("GIT_DIR", ".git"), ("GIT_WORK_TREE", ".")],
    );
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(json(&run)["diagnostics"][0]["location"]["line"], 3);
    let (args, _config, ignore) = repo.recorded_all();
    assert!(args.iter().any(|arg| arg == "--redact=100"), "{args:?}");
    assert!(!ignore.contains(FINGERPRINT), "{ignore}");
}

#[test]
fn a_report_that_names_a_file_that_is_not_staged_is_refused_whole() {
    // A scanner that reads the working tree, as a faulty one might: its report cannot be taken
    // for the result of the staged files.
    let repo = Repo::new("misreporting");
    repo.write("staged.txt", "clean\n");
    repo.stage("staged.txt");
    repo.write("elsewhere-name.txt", &format!("token = {}\n", repo.value));
    for args in [&["--staged"][..], &["--staged", "--json"][..]] {
        let run = repo.run_with(args, &[("STANDIN_MODE", "working-tree")]);
        assert_eq!(run.code, Some(2), "{run:?}");
        assert!(run.stderr.contains("not staged"), "{}", run.stderr);
        for text in [&run.stdout, &run.stderr] {
            assert_clean("the output", text, &repo.value);
            assert!(!text.contains("elsewhere-name"), "{text}");
        }
    }
}

// ---- usage and what is missing

#[test]
fn a_run_without_a_scope_or_with_an_unknown_option_is_a_usage_error() {
    let repo = Repo::new("usage");
    repo.stage_secret("src/app.txt");
    for args in [&[][..], &["--range"][..], &["--staged", "--nope"][..]] {
        let run = repo.run(args);
        assert_eq!(run.code, Some(2), "{args:?}: {run:?}");
        assert!(run.stdout.is_empty(), "{}", run.stdout);
        assert!(
            run.stderr.contains("codebase secrets --staged"),
            "{}",
            run.stderr
        );
        assert!(!repo.record.exists());
    }
}

#[test]
fn outside_a_git_repository_there_is_no_result() {
    let repo = Repo::new("no-git");
    let outside = repo.root.parent().unwrap().join("outside");
    fs::create_dir_all(&outside).unwrap();
    let mut command = repo.command(&["--staged"]);
    command
        .current_dir(&outside)
        .env("GIT_CEILING_DIRECTORIES", repo.root.parent().unwrap());
    let run = Run::from(command.output().unwrap());
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{}", run.stdout);
    assert!(run.stderr.contains("git"), "{}", run.stderr);
}

#[test]
fn a_scanner_that_is_not_installed_is_named() {
    let repo = Repo::new("not-installed");
    repo.stage_secret("src/app.txt");
    fs::remove_file(
        repo.bin
            .join(format!("gitleaks{}", std::env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    let run = repo.run(&["--staged"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{}", run.stdout);
    assert!(run.stderr.contains("gitleaks"), "{}", run.stderr);
    assert!(run.stderr.contains("cannot be found"), "{}", run.stderr);
}

// ---- round 2 of the review: a `.gitleaksignore` of the repository hides nothing

/// The fingerprint gitleaks gives the leak of `stage_secret`: file, rule, line.
const FINGERPRINT: &str = "src/app.txt:standin-secret:3";

#[test]
fn the_scanner_is_given_an_ignore_file_of_codebase_and_a_source_that_is_not_the_work_tree() {
    let repo = Repo::new("ignore-arguments");
    repo.stage_secret("src/app.txt");
    let run = repo.run(&["--staged"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let (args, _, ignore) = repo.recorded_all();
    let at = args
        .iter()
        .position(|arg| arg == "--gitleaks-ignore-path")
        .unwrap();
    let path = PathBuf::from(&args[at + 1]);
    assert!(
        path.starts_with(&repo.tmp),
        "{path:?} is not in the folder of Codebase"
    );
    assert!(!path.starts_with(&repo.root), "{path:?}");
    // Empty: it hides nothing.
    assert_eq!(ignore, "");
    // The source of the scan, the last argument, is the git directory: gitleaks reads a
    // `.gitleaksignore` in the source, and nothing a repository commits is in `.git`.
    let source = PathBuf::from(args.last().unwrap());
    assert!(source.is_absolute(), "{source:?}");
    assert_eq!(
        fs::canonicalize(&source).unwrap(),
        fs::canonicalize(repo.root.join(".git")).unwrap()
    );
    assert_ne!(
        fs::canonicalize(&source).unwrap(),
        fs::canonicalize(&repo.root).unwrap()
    );
}

#[test]
fn a_gitleaksignore_of_the_repository_hides_nothing_staged_untracked_or_committed() {
    for how in ["staged", "untracked", "committed"] {
        let repo = Repo::new(&format!("ignore-{how}"));
        repo.stage_secret("src/app.txt");
        repo.write(".gitleaksignore", &format!("{FINGERPRINT}\n"));
        match how {
            "staged" => repo.stage(".gitleaksignore"),
            "committed" => {
                // Committed with the secret out of the index again: the ignore file alone is in
                // history, the secret is staged after.
                repo.stage(".gitleaksignore");
                git(
                    &repo.root,
                    &[
                        "-c",
                        "user.name=t",
                        "-c",
                        "user.email=t@example.com",
                        "commit",
                        "-q",
                        "-m",
                        "ignore",
                        "--",
                        ".gitleaksignore",
                    ],
                );
            }
            _ => {}
        }
        let run = repo.run(&["--staged", "--json"]);
        assert_eq!(run.code, Some(1), "{how}: {run:?}");
        assert_eq!(json(&run)["diagnostics"][0]["location"]["line"], 3, "{how}");
    }
}

#[test]
fn the_control_a_scanner_left_to_the_repository_obeys_its_gitleaksignore() {
    // The stand-in, given no ignore file and the work tree as its source, reads the repository's
    // `.gitleaksignore` as gitleaks does, and finds nothing: so the test above means something.
    let repo = Repo::new("ignore-control");
    repo.stage_secret("src/app.txt");
    repo.write(".gitleaksignore", &format!("{FINGERPRINT}\n"));
    let control = Command::new(standin())
        .args(["git", "--staged"])
        .current_dir(&repo.root)
        .env("STANDIN_SECRET", &repo.value)
        .output()
        .unwrap();
    assert_eq!(control.status.code(), Some(0), "the control hides nothing");
}
