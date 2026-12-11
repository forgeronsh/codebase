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
            // A scanner that prints on stderr gives no result: gitleaks run to print errors only
            // prints nothing there when its scan ends.
            let chatty = env.contains(&("STANDIN_MODE", "chatty"));
            assert_eq!(
                run.code,
                Some(if chatty { 2 } else { 1 }),
                "{env:?} {args:?}: {run:?}"
            );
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

#[test]
fn a_scanner_that_exits_1_without_a_report_is_a_failure_not_a_finding() {
    let repo = Repo::new("crash");
    repo.stage_secret("src/app.txt");
    for (mode, args) in [
        ("crash", &["--staged"][..]),
        ("crash", &["--staged", "--json"][..]),
        // Exit 1 says it found something, and its valid report holds nothing.
        ("empty-exit-1", &["--staged"][..]),
    ] {
        let run = repo.run_with(args, &[("STANDIN_MODE", mode)]);
        assert_eq!(run.code, Some(2), "{run:?}");
        assert!(run.stdout.is_empty(), "{}", run.stdout);
        assert_clean("stderr", &run.stderr, &repo.value);
        assert!(run.stderr.contains("gitleaks"), "{}", run.stderr);
    }
}

#[test]
fn a_scanner_that_exits_0_with_a_report_that_is_not_json_is_a_failure() {
    let repo = Repo::new("garbage");
    repo.stage_secret("src/app.txt");
    for args in [&["--staged"][..], &["--staged", "--json"][..]] {
        let run = repo.run_with(args, &[("STANDIN_MODE", "garbage")]);
        assert_eq!(run.code, Some(2), "{run:?}");
        assert!(run.stdout.is_empty(), "{}", run.stdout);
        assert_clean("stderr", &run.stderr, &repo.value);
        assert!(run.stderr.contains("gitleaks"), "{}", run.stderr);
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

// ---- CB-80: the scopes of commits, a range (base..head) and the whole history

/// The output of git in `root`, away from any repository the test itself runs in.
fn git_out(root: &Path, args: &[&str]) -> String {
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
    let output = git.output().unwrap();
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

impl Repo {
    /// Commits what is in the work tree, and returns the full id of the commit.
    fn commit(&self, message: &str) -> String {
        git(&self.root, &["add", "-A"]);
        git(
            &self.root,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                message,
            ],
        );
        git_out(&self.root, &["rev-parse", "HEAD"])
    }

    /// A commit that adds `path`, a file the scanner will report on its third line; returns the
    /// commit's id, which is not the planted value.
    fn commit_adding(&self, path: &str, message: &str) -> String {
        self.write(path, &format!("one\ntwo\ntoken = {}\nfour\n", self.value));
        self.commit(message)
    }

    /// A commit that adds a file with nothing in it to find.
    fn commit_clean(&self, path: &str, message: &str) -> String {
        self.write(path, "nothing here\n");
        self.commit(message)
    }
}

/// A history of five commits: a secret added then removed, then a clean one, a secret added
/// that stays, and a clean one. Returns the ids, oldest first.
fn history_of_five(repo: &Repo) -> [String; 5] {
    let first = repo.commit_adding("old.txt", "adds a secret");
    fs::remove_file(repo.root.join("old.txt")).unwrap();
    let second = repo.commit("removes it");
    let third = repo.commit_clean("base.txt", "a base");
    let fourth = repo.commit_adding("new.txt", "adds another");
    let fifth = repo.commit_clean("last.txt", "something after");
    [first, second, third, fourth, fifth]
}

#[test]
fn the_history_reports_a_secret_added_then_removed_with_its_commit_and_the_staged_scope_does_not() {
    let repo = Repo::new("history-added-removed");
    let first = repo.commit_adding("src/app.txt", "adds a secret");
    fs::remove_file(repo.root.join("src/app.txt")).unwrap();
    let second = repo.commit("removes it");
    // Something staged, so that the staged scan has a file to look at.
    repo.write("later.txt", "nothing here\n");
    repo.stage("later.txt");

    let run = repo.run(&["--history"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stdout.contains("src/app.txt:3"), "{}", run.stdout);
    assert!(run.stdout.contains(&first), "{}", run.stdout);
    assert!(!run.stdout.contains(&second), "{}", run.stdout);
    assert!(run.stderr.is_empty(), "{}", run.stderr);

    let document = json(&repo.run(&["--history", "--json"]));
    assert_eq!(document["ok"], false);
    let findings = document["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{document}");
    let finding = &findings[0];
    assert_eq!(finding["rule"], "standin-secret");
    assert_eq!(finding["severity"], "error");
    assert_eq!(finding["location"]["path"], "src/app.txt");
    assert_eq!(finding["location"]["line"], 3);
    assert!(
        finding["message"].as_str().unwrap().contains(&first),
        "{finding}"
    );

    // The same repository, the staged scope: the secret is not in the index.
    let staged = repo.run(&["--staged"]);
    assert_eq!(staged.code, Some(0), "{staged:?}");
    assert!(!staged.stdout.contains(&first), "{}", staged.stdout);
}

#[test]
fn a_range_reports_the_commits_of_the_range_only_not_those_of_base_or_before() {
    let repo = Repo::new("range");
    let [before, _removed, base, added, head] = history_of_five(&repo);
    // base..head: the commit that adds new.txt and the one after it.
    let run = repo.run(&["--range", &format!("{base}..{head}"), "--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = json(&run);
    let findings = document["diagnostics"].as_array().unwrap();
    assert_eq!(findings.len(), 1, "{document}");
    assert_eq!(findings[0]["location"]["path"], "new.txt");
    assert!(
        findings[0]["message"].as_str().unwrap().contains(&added),
        "{document}"
    );
    for text in [&run.stdout, &run.stderr] {
        assert!(!text.contains("old.txt"), "{text}");
        assert!(!text.contains(&before), "{text}");
    }
    // The secret of the base itself is not in the range, nor is what is before it.
    let earlier = repo.run(&["--range", &format!("{before}..{base}")]);
    assert_eq!(earlier.code, Some(0), "{earlier:?}");
    assert!(!earlier.stdout.contains("old.txt"), "{}", earlier.stdout);
    let after = repo.run(&["--range", &format!("{added}..{head}")]);
    assert_eq!(after.code, Some(0), "{after:?}");
    assert!(!after.stdout.contains("new.txt"), "{}", after.stdout);
    let past = repo.run(&["--range", &format!("{base}..{base}")]);
    assert_eq!(past.code, Some(0), "{past:?}");
}

#[test]
fn a_range_is_given_as_revisions_of_every_kind_and_both_spellings() {
    let repo = Repo::new("range-revisions");
    let [_, _, base, added, _] = history_of_five(&repo);
    git(
        &repo.root,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "tag.gpgsign=false",
            "tag",
            "-a",
            "-m",
            "a tag",
            "release",
            &base,
        ],
    );
    git(&repo.root, &["branch", "topic", &added]);
    for range in [
        "release..HEAD".to_owned(),
        format!("{}..HEAD", &base[..12]),
        "HEAD~2..HEAD".to_owned(),
        "release..topic".to_owned(),
        format!("{base}..{added}"),
    ] {
        for args in [
            vec!["--range".to_owned(), range.clone()],
            vec![format!("--range={range}")],
        ] {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let run = repo.run(&args);
            assert_eq!(run.code, Some(1), "{range}: {run:?}");
            assert!(run.stdout.contains("new.txt:3"), "{range}: {}", run.stdout);
            assert!(!run.stdout.contains("old.txt"), "{range}: {}", run.stdout);
        }
    }
}

#[test]
fn a_clean_history_and_a_clean_range_exit_0() {
    let repo = Repo::new("history-clean");
    let first = repo.commit_clean("a.txt", "one");
    repo.commit_clean("b.txt", "two");
    for args in [
        vec!["--history".to_owned()],
        vec!["--range".to_owned(), format!("{first}..HEAD")],
    ] {
        let mut with_json = args.clone();
        with_json.push("--json".to_owned());
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let run = repo.run(&args);
        assert_eq!(run.code, Some(0), "{run:?}");
        assert!(!run.stdout.contains("standin-secret"), "{}", run.stdout);
        let with_json: Vec<&str> = with_json.iter().map(String::as_str).collect();
        let document = json(&repo.run(&with_json));
        assert_eq!(document["ok"], true);
        assert!(document["diagnostics"].as_array().unwrap().is_empty());
    }
}

#[test]
fn nothing_in_scope_runs_no_scanner() {
    let repo = Repo::new("history-nothing");
    // A repository with no commit has no history.
    let run = repo.run(&["--history"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    assert!(!repo.record.exists(), "the scanner ran with no commit");
    // And a range with no commit in it.
    let head = repo.commit_adding("a.txt", "one");
    let empty = repo.run(&["--range", &format!("{head}..{head}")]);
    assert_eq!(empty.code, Some(0), "{empty:?}");
    assert!(!repo.record.exists(), "the scanner ran with no commit");
}

#[test]
fn the_scanner_is_told_the_commits_by_full_id_and_gets_codebase_s_files() {
    let repo = Repo::new("commit-arguments");
    let [_, _, base, _, head] = history_of_five(&repo);
    let run = repo.run(&["--range", "HEAD~2..HEAD"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let (args, config, ignore) = repo.recorded_all();
    // What the user typed is resolved: the scanner never sees a name, so that no revision can
    // be taken for an option, and the range cannot change between the resolution and the scan.
    let wanted = format!(
        "--log-opts={}..{head}",
        git_out(&repo.root, &["rev-parse", "HEAD~2"])
    );
    assert_eq!(base, git_out(&repo.root, &["rev-parse", "HEAD~2"]));
    assert_eq!(
        args.iter().filter(|arg| **arg == wanted).count(),
        1,
        "{args:?}"
    );
    assert!(!args.iter().any(|arg| arg.contains("HEAD")), "{args:?}");
    assert!(!args.iter().any(|arg| arg == "--staged"), "{args:?}");
    assert_protections(&repo, &args, &config, &ignore);

    let run = repo.run(&["--history"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let (args, config, ignore) = repo.recorded_all();
    assert_eq!(
        args.iter().filter(|arg| *arg == "--log-opts=--all").count(),
        1,
        "{args:?}"
    );
    assert_protections(&repo, &args, &config, &ignore);
}

/// What the scanner is given whatever the scope: the redaction, no way to read an allow
/// comment, Codebase's configuration and empty ignore file outside the repository, and the git
/// directory as the folder to scan.
fn assert_protections(repo: &Repo, args: &[String], config: &str, ignore: &str) {
    assert_eq!(args.first().map(String::as_str), Some("git"));
    for wanted in [
        "--redact=100",
        "--ignore-gitleaks-allow",
        "--report-format=json",
        "--report-path=-",
    ] {
        assert!(args.iter().any(|arg| arg == wanted), "{wanted}: {args:?}");
    }
    for option in ["--config", "--gitleaks-ignore-path"] {
        let at = args.iter().position(|arg| arg == option).unwrap();
        let path = PathBuf::from(&args[at + 1]);
        assert!(path.starts_with(&repo.tmp), "{option}: {path:?}");
        assert!(!path.starts_with(&repo.root), "{option}: {path:?}");
    }
    assert!(config.contains("useDefault = true"), "{config}");
    assert!(!config.contains("allowlist"), "{config}");
    assert_eq!(ignore, "");
    let source = PathBuf::from(args.last().unwrap());
    assert_eq!(
        fs::canonicalize(&source).unwrap(),
        fs::canonicalize(repo.root.join(".git")).unwrap()
    );
}

#[test]
fn no_output_of_a_range_or_the_history_holds_the_value_or_its_hash() {
    let hostile: [&[(&str, &str)]; 3] = [
        &[("STANDIN_UNREDACTED", "1")],
        &[("STANDIN_UNREDACTED", "1"), ("STANDIN_MODE", "chatty")],
        &[],
    ];
    for env in hostile {
        for scope in ["history", "range"] {
            for json in [false, true] {
                let repo = Repo::new("commits-never-the-value");
                let [before, .., head] = history_of_five(&repo);
                let range = format!("{before}..{head}");
                let mut args = match scope {
                    "history" => vec!["--history"],
                    _ => vec!["--range", range.as_str()],
                };
                if json {
                    args.push("--json");
                }
                let files = repo.files();
                let run = repo.run_with(&args, env);
                let chatty = env.contains(&("STANDIN_MODE", "chatty"));
                assert_eq!(
                    run.code,
                    Some(if chatty { 2 } else { 1 }),
                    "{env:?} {args:?}: {run:?}"
                );
                assert_clean("stdout", &run.stdout, &repo.value);
                assert_clean("stderr", &run.stderr, &repo.value);
                assert_eq!(
                    repo.files(),
                    files,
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
}

#[test]
fn the_unredacted_stand_in_prints_the_value_and_its_hash_for_a_commit_too() {
    // The control of the test above: without Codebase's redaction flag, the stand-in's report of
    // a commit holds the value and its hash, and names the commit.
    let repo = Repo::new("commits-control");
    let [first, ..] = history_of_five(&repo);
    let output = Command::new(standin())
        .args(["git", "--log-opts=--all"])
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
    assert!(stdout.contains(&first), "{stdout}");
}

#[test]
fn a_gitleaksignore_of_the_repository_hides_nothing_from_a_range_or_the_history() {
    for how in ["staged", "untracked", "committed"] {
        let repo = Repo::new(&format!("commits-ignore-{how}"));
        let before = repo.commit_clean("a.txt", "a base");
        let added = repo.commit_adding("src/app.txt", "adds a secret");
        repo.write(
            ".gitleaksignore",
            &format!("{added}:src/app.txt:standin-secret:3\n"),
        );
        match how {
            "staged" => repo.stage(".gitleaksignore"),
            "committed" => {
                repo.commit("ignores it");
            }
            _ => {}
        }
        let range = format!("{before}..HEAD");
        for args in [&["--history"][..], &["--range", &range][..]] {
            let run = repo.run(args);
            assert_eq!(run.code, Some(1), "{how} {args:?}: {run:?}");
            assert!(
                run.stdout.contains("src/app.txt:3"),
                "{how}: {}",
                run.stdout
            );
            assert!(run.stdout.contains(&added), "{how}: {}", run.stdout);
        }
    }
}

#[test]
fn the_control_a_scanner_left_to_the_repository_obeys_its_gitleaksignore_in_a_history() {
    let repo = Repo::new("commits-ignore-control");
    let added = repo.commit_adding("src/app.txt", "adds a secret");
    repo.write(
        ".gitleaksignore",
        &format!("{added}:src/app.txt:standin-secret:3\n"),
    );
    let control = Command::new(standin())
        .args(["git", "--log-opts=--all"])
        .current_dir(&repo.root)
        .env("STANDIN_SECRET", &repo.value)
        .output()
        .unwrap();
    assert_eq!(control.status.code(), Some(0), "the control hides nothing");
}

#[test]
fn a_gitleaks_toml_and_an_allow_comment_hide_nothing_from_the_history() {
    let repo = Repo::new("commits-toml");
    repo.write(".gitleaks.toml", "[allowlist]\npaths = [\"src/app.txt\"]\n");
    repo.commit_adding("src/app.txt", "adds a secret");
    let run = repo.run(&["--history"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    repo.write(
        "src/other.txt",
        &format!("token = {} # gitleaks:allow\n", repo.value),
    );
    repo.commit("allowed by a comment");
    let run = repo.run(&["--history"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stdout.contains("src/other.txt:1"), "{}", run.stdout);
}

#[test]
fn a_report_that_names_a_commit_outside_the_scope_is_refused_whole() {
    // A scanner that reads every commit, as a faulty one might: its report cannot be taken for
    // the result of the range.
    let repo = Repo::new("commits-misreporting");
    let first = repo.commit_adding("elsewhere-name.txt", "adds a secret");
    let base = repo.commit_clean("a.txt", "one");
    repo.commit_clean("b.txt", "two");
    for args in [
        vec!["--range".to_owned(), format!("{base}..HEAD")],
        vec![
            "--range".to_owned(),
            format!("{base}..HEAD"),
            "--json".to_owned(),
        ],
    ] {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let run = repo.run_with(&args, &[("STANDIN_MODE", "all-commits")]);
        assert_eq!(run.code, Some(2), "{run:?}");
        assert!(run.stdout.is_empty(), "{}", run.stdout);
        assert!(run.stderr.contains("not in the scope"), "{}", run.stderr);
        for text in [&run.stdout, &run.stderr] {
            assert_clean("the output", text, &repo.value);
            assert!(!text.contains("elsewhere-name"), "{text}");
            assert!(!text.contains(&first), "{text}");
        }
    }
}

#[test]
fn a_scope_is_required_once_and_a_range_has_two_commits() {
    let repo = Repo::new("commits-usage");
    let head = repo.commit_adding("a.txt", "one");
    let own = format!("{head}..{head}");
    let cases: Vec<Vec<&str>> = vec![
        vec!["--staged", "--history"],
        vec!["--history", "--range", &own],
        vec!["--staged", "--range", &own],
        vec!["--history", "--history"],
        vec!["--range"],
        vec!["--range="],
        vec!["--range", "HEAD"],
        vec!["--range", "HEAD...HEAD"],
        vec!["--range", "..HEAD"],
        vec!["--range", "HEAD.."],
        vec!["--range", "HEAD..HEAD..HEAD"],
        vec!["--range", "--history"],
        vec!["--history", "HEAD"],
    ];
    for args in cases {
        let run = repo.run(&args);
        assert_eq!(run.code, Some(2), "{args:?}: {run:?}");
        assert!(run.stdout.is_empty(), "{args:?}: {}", run.stdout);
        assert!(
            run.stderr.contains("codebase secrets --staged"),
            "{args:?}: {}",
            run.stderr
        );
        assert!(!repo.record.exists(), "{args:?}: the scanner ran");
    }
}

#[test]
fn a_revision_that_is_not_a_commit_is_named_and_gives_no_result() {
    let repo = Repo::new("commits-unknown");
    repo.commit_adding("a.txt", "one");
    for range in ["nosuch..HEAD", "HEAD..nosuch", "HEAD~9..HEAD"] {
        for args in [&["--range", range][..], &["--range", range, "--json"][..]] {
            let run = repo.run(args);
            assert_eq!(run.code, Some(2), "{range}: {run:?}");
            assert!(run.stdout.is_empty(), "{}", run.stdout);
            assert!(run.stderr.contains("is not a commit"), "{}", run.stderr);
            assert!(!repo.record.exists(), "the scanner ran");
        }
    }
}

#[test]
fn a_revision_that_looks_like_an_option_is_a_revision_and_nothing_more() {
    let repo = Repo::new("commits-option");
    repo.commit_adding("a.txt", "one");
    let target = repo.root.parent().unwrap().join("written-by-a-revision");
    let option = format!("--output={}", target.display());
    for range in [format!("{option}..HEAD"), format!("HEAD..{option}")] {
        for args in [
            vec!["--range".to_owned(), range.clone()],
            vec![format!("--range={range}")],
        ] {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let run = repo.run(&args);
            assert_eq!(run.code, Some(2), "{range}: {run:?}");
            assert!(run.stdout.is_empty(), "{}", run.stdout);
            assert!(!target.exists(), "a revision was taken for an option");
            assert!(!repo.record.exists(), "the scanner ran");
        }
    }
}

#[test]
fn the_history_of_a_shallow_clone_is_refused_for_it_is_not_the_history() {
    let repo = Repo::new("commits-shallow");
    let [first, .., head] = history_of_five(&repo);
    let clone = repo.root.parent().unwrap().join("shallow");
    git(
        &repo.root,
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            "--no-local",
            repo.root.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    assert_eq!(
        git_out(&clone, &["rev-parse", "--is-shallow-repository"]),
        "true"
    );
    let mut command = repo.command(&["--history", "--json"]);
    command.current_dir(&clone);
    let run = Run::from(command.output().unwrap());
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{}", run.stdout);
    assert!(run.stderr.contains("shallow"), "{}", run.stderr);
    assert!(!repo.record.exists(), "the scanner ran");
    // A range whose base the clone lacks says so, with the same hint.
    let mut command = repo.command(&["--range", &format!("{first}..{head}")]);
    command.current_dir(&clone);
    let run = Run::from(command.output().unwrap());
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stderr.contains("is not a commit"), "{}", run.stderr);
    assert!(run.stderr.contains("shallow"), "{}", run.stderr);
}

#[test]
fn a_range_does_not_read_the_staged_files_nor_the_history_the_unreachable_index() {
    // The scopes are separate: a secret staged and not committed is in neither commit scope.
    let repo = Repo::new("commits-not-staged");
    let base = repo.commit_clean("a.txt", "one");
    repo.stage_secret("staged.txt");
    for args in [
        &["--history"][..],
        &["--range", &format!("{base}..HEAD")][..],
    ] {
        let run = repo.run(args);
        assert_eq!(run.code, Some(0), "{args:?}: {run:?}");
    }
}

// ---- round 2 of the review: merge commits, and a range at the edge of a shallow clone

/// Runs git in `root`, away from any repository the test runs in and with the identity of the
/// tests (a merge makes a commit, and a runner may have none), and returns its output.
fn git_try(root: &Path, args: &[&str]) -> Output {
    let mut git = Command::new("git");
    git.args([
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.com",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "merge.autoStash=false",
    ])
    .args(args)
    .current_dir(root);
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        git.env_remove(name);
    }
    git.output().unwrap()
}

/// Whether git succeeds. A merge that conflicts does not.
fn git_succeeds(root: &Path, args: &[&str]) -> bool {
    git_try(root, args).status.success()
}

/// Runs git and says why when it fails, with what it printed.
fn git_must(root: &Path, args: &[&str]) {
    let output = git_try(root, args);
    assert!(
        output.status.success(),
        "git {args:?} failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A repository where `main` and `side` change the same line, and the merge that resolves the
/// conflict writes the planted value there. Returns the base commit and the merge commit.
fn conflict_resolved_with_the_value(repo: &Repo) -> (String, String) {
    repo.write("f.txt", "one\nline=base\nthree\n");
    let base = repo.commit("base");
    git(&repo.root, &["checkout", "-q", "-b", "side"]);
    repo.write("f.txt", "one\nline=side\nthree\n");
    repo.commit("side edit");
    git(&repo.root, &["checkout", "-q", "-"]);
    repo.write("f.txt", "one\nline=main\nthree\n");
    repo.commit("main edit");
    assert!(
        !git_succeeds(&repo.root, &["merge", "-q", "--no-edit", "side"]),
        "the merge was to conflict"
    );
    repo.write("f.txt", &format!("one\nline={}\nthree\n", repo.value));
    let merge = repo.commit("resolves the conflict");
    (base, merge)
}

#[test]
fn a_secret_only_a_merge_introduces_is_reported_with_the_merge_commit() {
    let repo = Repo::new("merge-resolution");
    let (base, merge) = conflict_resolved_with_the_value(&repo);
    let range = format!("{base}..HEAD");
    for args in [&["--history"][..], &["--range", &range][..]] {
        let run = repo.run(args);
        assert_eq!(run.code, Some(1), "{args:?}: {run:?}");
        assert!(run.stdout.contains(&merge), "{args:?}: {}", run.stdout);
        // The file is the file, not what gitleaks makes of a conflict's header.
        assert!(run.stdout.contains("f.txt:2"), "{args:?}: {}", run.stdout);
        assert!(!run.stdout.contains("b/f.txt"), "{args:?}: {}", run.stdout);
        assert_clean("stdout", &run.stdout, &repo.value);
    }
}

#[test]
fn a_secret_added_by_a_merge_without_a_conflict_is_reported_too() {
    let repo = Repo::new("merge-evil");
    repo.commit_clean("a.txt", "base");
    git(&repo.root, &["checkout", "-q", "-b", "side"]);
    repo.commit_clean("side.txt", "side");
    git(&repo.root, &["checkout", "-q", "-"]);
    let before = repo.commit_clean("main.txt", "main");
    git_must(
        &repo.root,
        &["merge", "-q", "--no-commit", "--no-ff", "side"],
    );
    let merge = repo.commit_adding("dir/evil.txt", "a merge that adds a file");
    let range = format!("{before}..HEAD");
    for args in [&["--history"][..], &["--range", &range][..]] {
        let run = repo.run(args);
        assert_eq!(run.code, Some(1), "{args:?}: {run:?}");
        assert!(run.stdout.contains(&merge), "{args:?}: {}", run.stdout);
        assert!(run.stdout.contains("dir/evil.txt:3"), "{}", run.stdout);
    }
}

#[test]
fn a_merge_that_only_combines_its_parents_adds_no_finding_and_a_side_secret_is_one() {
    let repo = Repo::new("merge-combines");
    let base = repo.commit_clean("a.txt", "base");
    let on_main = repo.commit_adding("on-main.txt", "a secret on main");
    git(&repo.root, &["checkout", "-q", "-b", "side", &base]);
    let on_side = repo.commit_adding("on-side.txt", "a secret on side");
    git(&repo.root, &["checkout", "-q", "-"]);
    repo.commit_clean("main.txt", "main goes on");
    git_must(&repo.root, &["merge", "-q", "--no-edit", "--no-ff", "side"]);
    let merge = git_out(&repo.root, &["rev-parse", "HEAD"]);
    let range = format!("{base}..HEAD");
    for args in [
        &["--history", "--json"][..],
        &["--range", &range, "--json"][..],
    ] {
        let run = repo.run(args);
        assert_eq!(run.code, Some(1), "{args:?}: {run:?}");
        let document = json(&run);
        let mut seen: Vec<(String, String)> = document["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| {
                (
                    finding["location"]["path"].as_str().unwrap().to_owned(),
                    finding["message"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        seen.sort();
        // Once per commit that holds a secret, the two commits and not the merge.
        assert_eq!(seen.len(), 2, "{args:?}: {document}");
        assert_eq!(seen[0].0, "on-main.txt");
        assert!(seen[0].1.contains(&on_main), "{seen:?}");
        assert_eq!(seen[1].0, "on-side.txt");
        assert!(seen[1].1.contains(&on_side), "{seen:?}");
        assert!(!run.stdout.contains(&merge), "{args:?}: {}", run.stdout);
    }
}

#[test]
fn merges_are_read_as_what_they_changed_only_when_the_scope_holds_one() {
    let repo = Repo::new("merge-arguments");
    let base = repo.commit_clean("a.txt", "base");
    git(&repo.root, &["checkout", "-q", "-b", "side"]);
    let side = repo.commit_clean("side.txt", "side");
    git(&repo.root, &["checkout", "-q", "-"]);
    repo.commit_clean("main.txt", "main");
    // A scope with no merge in it is given no option that an older git could refuse.
    let run = repo.run(&["--range", &format!("{base}..{side}")]);
    assert_eq!(run.code, Some(0), "{run:?}");
    let (args, ..) = repo.recorded_all();
    assert!(!args.iter().any(|arg| arg.contains("remerge")), "{args:?}");
    git_must(&repo.root, &["merge", "-q", "--no-edit", "--no-ff", "side"]);
    let head = git_out(&repo.root, &["rev-parse", "HEAD"]);
    let run = repo.run(&["--range", &format!("{base}..HEAD")]);
    assert_eq!(run.code, Some(0), "{run:?}");
    let (args, ..) = repo.recorded_all();
    let wanted = format!("--log-opts=--remerge-diff {base}..{head}");
    assert_eq!(
        args.iter().filter(|arg| **arg == wanted).count(),
        1,
        "{args:?}"
    );
    let run = repo.run(&["--history"]);
    assert_eq!(run.code, Some(0), "{run:?}");
    let (args, ..) = repo.recorded_all();
    assert_eq!(
        args.iter()
            .filter(|arg| *arg == "--log-opts=--remerge-diff --all")
            .count(),
        1,
        "{args:?}"
    );
}

/// A repository whose last commit is an octopus merge (three parents) that adds the planted
/// value in a file of its own. Returns the base commit, the head of one merged branch and the
/// merge.
fn octopus_that_adds_the_value(repo: &Repo) -> (String, String, String) {
    let base = repo.commit_clean("a.txt", "base");
    let main = git_out(&repo.root, &["rev-parse", "--abbrev-ref", "HEAD"]);
    git(&repo.root, &["checkout", "-q", "-b", "one", &base]);
    let one = repo.commit_clean("one.txt", "one");
    git(&repo.root, &["checkout", "-q", "-b", "two", &base]);
    repo.commit_clean("two.txt", "two");
    git(&repo.root, &["checkout", "-q", &main]);
    repo.commit_clean("main.txt", "main");
    git_must(
        &repo.root,
        &["merge", "-q", "--no-commit", "--no-ff", "one", "two"],
    );
    let merge = repo.commit_adding("evil.txt", "an octopus merge that adds a file");
    let parents = git_out(&repo.root, &["rev-list", "--no-walk", "--parents", &merge]);
    assert_eq!(parents.split(' ').count(), 4, "not an octopus: {parents}");
    (base, one, merge)
}

#[test]
fn a_scope_that_holds_an_octopus_merge_is_refused_rather_than_read_in_part() {
    let repo = Repo::new("merge-octopus");
    let (base, _, merge) = octopus_that_adds_the_value(&repo);
    let range = format!("{base}..HEAD");
    for args in [
        &["--history"][..],
        &["--range", &range][..],
        &["--history", "--json"][..],
    ] {
        let run = repo.run(args);
        assert_eq!(run.code, Some(2), "{args:?}: {run:?}");
        assert!(run.stdout.is_empty(), "{args:?}: {}", run.stdout);
        assert!(run.stderr.contains("octopus"), "{args:?}: {}", run.stderr);
        assert!(run.stderr.contains(&merge), "{args:?}: {}", run.stderr);
        assert_clean("stderr", &run.stderr, &repo.value);
    }
}

#[test]
fn a_range_without_the_octopus_merge_is_scanned_as_before() {
    let repo = Repo::new("merge-octopus-outside");
    let (base, one, _) = octopus_that_adds_the_value(&repo);
    let run = repo.run(&["--range", &format!("{base}..{one}")]);
    assert_eq!(run.code, Some(0), "{run:?}");
    let (args, ..) = repo.recorded_all();
    assert!(!args.iter().any(|arg| arg.contains("remerge")), "{args:?}");
}

#[test]
fn the_file_of_a_resolved_conflict_keeps_its_name_when_a_b_folder_holds_the_same_name() {
    let repo = Repo::new("merge-b-folder");
    repo.write("b/f.txt", "nothing here\n");
    let (base, merge) = conflict_resolved_with_the_value(&repo);
    let range = format!("{base}..HEAD");
    for args in [&["--history"][..], &["--range", &range][..]] {
        let run = repo.run(args);
        assert_eq!(run.code, Some(1), "{args:?}: {run:?}");
        assert!(run.stdout.contains(&merge), "{args:?}: {}", run.stdout);
        assert!(run.stdout.contains(" f.txt:2"), "{args:?}: {}", run.stdout);
        assert!(!run.stdout.contains("b/f.txt"), "{args:?}: {}", run.stdout);
    }
}

/// A history of three commits whose second adds the planted value and whose third removes it.
/// Returns the ids, oldest first.
fn added_then_removed(repo: &Repo) -> [String; 3] {
    let base = repo.commit_clean("a.txt", "base");
    let added = repo.commit_adding("s.txt", "adds a secret");
    fs::remove_file(repo.root.join("s.txt")).unwrap();
    let removed = repo.commit("removes it");
    [base, added, removed]
}

/// Asserts that `--history` and the range `base..HEAD` both report the secret of `commit`.
fn assert_commit_reported(repo: &Repo, base: &str, commit: &str, env: &[(&str, &str)], what: &str) {
    let range = format!("{base}..HEAD");
    for args in [&["--history"][..], &["--range", &range][..]] {
        let run = repo.run_with(args, env);
        assert_eq!(run.code, Some(1), "{what} {args:?}: {run:?}");
        assert!(
            run.stdout.contains(commit),
            "{what} {args:?}: {}",
            run.stdout
        );
        assert_clean("stdout", &run.stdout, &repo.value);
        assert_clean("stderr", &run.stderr, &repo.value);
    }
}

#[test]
fn a_git_configuration_that_changes_the_patch_hides_nothing() {
    for (key, value) in [
        ("color.ui", "always"),
        ("color.diff", "always"),
        ("log.showSignature", "true"),
        ("diff.orderFile", "does-not-exist"),
    ] {
        let repo = Repo::new("config-patch");
        let [base, added, _] = added_then_removed(&repo);
        git_must(&repo.root, &["config", key, value]);
        assert_commit_reported(&repo, &base, &added, &[], key);
    }
}

#[test]
fn settings_of_the_caller_s_environment_hide_nothing() {
    let repo = Repo::new("config-environment");
    let [base, added, _] = added_then_removed(&repo);
    let given: [&[(&str, &str)]; 2] = [
        &[
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "color.ui"),
            ("GIT_CONFIG_VALUE_0", "always"),
        ],
        &[("GIT_CONFIG_PARAMETERS", "'color.ui'='always'")],
    ];
    for env in given {
        assert_commit_reported(&repo, &base, &added, env, &format!("{env:?}"));
    }
}

#[test]
fn a_secret_of_the_root_commit_is_reported_whatever_log_show_root_says() {
    let repo = Repo::new("config-root");
    let root = repo.commit_adding("s.txt", "a root commit with a secret");
    git_must(&repo.root, &["config", "log.showRoot", "false"]);
    let run = repo.run(&["--history"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stdout.contains(&root), "{}", run.stdout);
}

#[test]
fn a_committed_gitattributes_that_hides_the_diff_hides_nothing() {
    for attributes in ["* -diff\n", "* binary\n", "*.txt diff=hidden\n"] {
        let repo = Repo::new("attributes");
        let [base, added, _] = added_then_removed(&repo);
        git_must(&repo.root, &["config", "diff.hidden.textconv", "true"]);
        repo.write(".gitattributes", attributes);
        repo.commit("attributes");
        assert_commit_reported(&repo, &base, &added, &[], attributes);
    }
}

#[test]
fn attributes_of_the_clone_itself_are_refused_in_every_scope() {
    let repo = Repo::new("info-attributes");
    let [base, ..] = added_then_removed(&repo);
    repo.stage_secret("staged.txt");
    let info = repo.root.join(".git").join("info");
    fs::create_dir_all(&info).unwrap();
    fs::write(info.join("attributes"), "# a comment\n\n").unwrap();
    let run = repo.run(&["--history"]);
    assert_eq!(run.code, Some(1), "comments only: {run:?}");
    fs::write(info.join("attributes"), "* -diff\n").unwrap();
    let range = format!("{base}..HEAD");
    for args in [
        &["--history"][..],
        &["--range", &range][..],
        &["--staged"][..],
    ] {
        let run = repo.run(args);
        assert_eq!(run.code, Some(2), "{args:?}: {run:?}");
        assert!(run.stdout.is_empty(), "{args:?}: {}", run.stdout);
        assert!(
            run.stderr.contains("attributes"),
            "{args:?}: {}",
            run.stderr
        );
    }
}

#[test]
fn a_big_file_threshold_does_not_make_a_file_binary() {
    let repo = Repo::new("big-file");
    let [base, added, _] = added_then_removed(&repo);
    git_must(&repo.root, &["config", "core.bigFileThreshold", "10"]);
    assert_commit_reported(&repo, &base, &added, &[], "core.bigFileThreshold");
}

#[test]
fn attributes_of_the_clone_that_are_not_utf_8_are_refused_too() {
    let repo = Repo::new("info-attributes-bytes");
    let [base, ..] = added_then_removed(&repo);
    let info = repo.root.join(".git").join("info");
    fs::create_dir_all(&info).unwrap();
    fs::write(info.join("attributes"), b"# \xff\n* -diff\n").unwrap();
    let range = format!("{base}..HEAD");
    for args in [&["--history"][..], &["--range", &range][..]] {
        let run = repo.run(args);
        assert_eq!(run.code, Some(2), "{args:?}: {run:?}");
        assert!(
            run.stderr.contains("attributes"),
            "{args:?}: {}",
            run.stderr
        );
    }
}

#[test]
fn a_git_trace_of_the_caller_is_not_taken_for_an_error_of_the_scanner() {
    let repo = Repo::new("trace");
    let [base, added, _] = added_then_removed(&repo);
    for name in [
        "GIT_TRACE",
        "GIT_TRACE2",
        "GIT_TRACE_SETUP",
        "GIT_TRACE_PERFORMANCE",
        "GIT_TRACE_FSMONITOR",
        "GIT_TRACE_SOME_FUTURE_ONE",
    ] {
        assert_commit_reported(&repo, &base, &added, &[(name, "1")], name);
    }
    // A trace the user's configuration asks for is not one either (git reads `trace2.*` only
    // from the user's and the system's configuration).
    let global = repo.root.parent().unwrap().join("global.gitconfig");
    for key in ["normalTarget", "eventTarget", "perfTarget"] {
        fs::write(&global, format!("[trace2]\n\t{key} = 2\n")).unwrap();
        let env = [("GIT_CONFIG_GLOBAL", global.to_str().unwrap())];
        assert_commit_reported(&repo, &base, &added, &env, key);
    }
}

#[test]
fn a_bare_repository_is_named_as_such() {
    let repo = Repo::new("bare-source");
    added_then_removed(&repo);
    let bare = repo.root.parent().unwrap().join("bare.git");
    git_must(
        &repo.root,
        &["clone", "-q", "--bare", ".", bare.to_str().unwrap()],
    );
    for args in [&["--history"][..], &["--staged"][..]] {
        let mut command = repo.command(args);
        command.current_dir(&bare);
        let run = Run::from(command.output().unwrap());
        assert_eq!(run.code, Some(2), "{args:?}: {run:?}");
        assert!(
            run.stderr.contains("bare repository"),
            "{args:?}: {}",
            run.stderr
        );
    }
}

#[test]
fn a_replace_ref_or_a_graft_hides_no_commit() {
    let repo = Repo::new("replace");
    let [base, added, removed] = added_then_removed(&repo);
    // A commit with the tree and the parent of the one before: the secret's commit, replaced by
    // it, adds nothing.
    let tree = git_out(&repo.root, &["rev-parse", &format!("{base}^{{tree}}")]);
    let stand_in = git_out(
        &repo.root,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit-tree",
            &tree,
            "-p",
            &base,
            "-m",
            "stands in",
        ],
    );
    git_must(&repo.root, &["replace", &added, &stand_in]);
    assert_commit_reported(&repo, &base, &added, &[], "replace");
    git_must(&repo.root, &["replace", "-d", &added]);
    // A graft that gives the last commit the base as its parent: the secret's commit is out of
    // the history git walks.
    fs::write(
        repo.root.join(".git").join("info").join("grafts"),
        format!("{removed} {base}\n"),
    )
    .unwrap();
    assert_commit_reported(&repo, &base, &added, &[], "graft");
}

#[test]
fn a_partial_clone_that_cannot_fetch_an_object_gives_no_result() {
    let repo = Repo::new("partial-source");
    added_then_removed(&repo);
    git_must(&repo.root, &["config", "uploadpack.allowFilter", "true"]);
    let clone = repo.root.parent().unwrap().join("partial");
    git_must(
        &repo.root,
        &[
            "clone",
            "-q",
            "--no-local",
            "--filter=blob:none",
            &format!("file://{}", repo.root.display()),
            clone.to_str().unwrap(),
        ],
    );
    let gone = repo.root.parent().unwrap().join("partial-source-gone");
    fs::rename(&repo.root, &gone).unwrap();
    let mut command = repo.command(&["--history"]);
    command.current_dir(&clone);
    let run = Run::from(command.output().unwrap());
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{}", run.stdout);
    assert!(run.stderr.contains("printed an error"), "{}", run.stderr);
    fs::rename(&gone, &repo.root).unwrap();
}

/// A clone of `repo` that holds `depth` commits, and the folder it is in.
fn shallow_clone(repo: &Repo, name: &str, depth: &str) -> PathBuf {
    let clone = repo.root.parent().unwrap().join(name);
    git(
        &repo.root,
        &[
            "clone",
            "-q",
            "--depth",
            depth,
            "--no-local",
            repo.root.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    assert_eq!(
        git_out(&clone, &["rev-parse", "--is-shallow-repository"]),
        "true"
    );
    clone
}

fn run_in(repo: &Repo, folder: &Path, args: &[&str]) -> Run {
    let mut command = repo.command(args);
    command.current_dir(folder);
    Run::from(command.output().unwrap())
}

#[test]
fn a_range_that_reaches_the_edge_of_a_shallow_clone_is_refused_not_read_as_shorter() {
    let repo = Repo::new("shallow-edge");
    let [_, _, base, _, head] = history_of_five(&repo);
    let clone = shallow_clone(&repo, "shallow-edge-clone", "1");
    // The base is fetched, and not what is between it and the head: the range lists the head
    // only, and the commit with the secret is not there.
    git_must(&clone, &["fetch", "-q", "--depth", "1", "origin", &base]);
    let range = format!("{base}..{head}");
    assert_eq!(
        git_out(&clone, &["rev-list", &range]).lines().count(),
        1,
        "the repro: the range lists the head alone"
    );
    for args in [
        vec!["--range", range.as_str()],
        vec!["--range", range.as_str(), "--json"],
    ] {
        let run = run_in(&repo, &clone, &args);
        assert_eq!(run.code, Some(2), "{args:?}: {run:?}");
        assert!(run.stdout.is_empty(), "{}", run.stdout);
        assert!(run.stderr.contains("shallow"), "{}", run.stderr);
        assert!(!repo.record.exists(), "the scanner ran");
    }
}

#[test]
fn a_range_of_a_shallow_clone_that_is_complete_is_scanned() {
    let repo = Repo::new("shallow-complete");
    let [_, _, base, added, head] = history_of_five(&repo);
    // Three commits: the head, the one that adds the secret, and the base, which is the edge and
    // not in the range.
    let clone = shallow_clone(&repo, "shallow-complete-clone", "3");
    let run = run_in(&repo, &clone, &["--range", &format!("{base}..{head}")]);
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(run.stdout.contains("new.txt:3"), "{}", run.stdout);
    assert!(run.stdout.contains(&added), "{}", run.stdout);
}

/// A SIGTERM during the scan ends the run by its own return, so that the temporary folder of the
/// run goes: no `codebase-secrets-*` is left in the temporary folder, and the run gives no result.
#[cfg(unix)]
#[test]
fn a_run_stopped_by_sigterm_leaves_no_temporary_folder() {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let repo = Repo::new("sigterm");
    repo.stage_secret("a.txt");
    let mut command = repo.command(&["--staged"]);
    command
        .env("STANDIN_MODE", "hang")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = command.spawn().unwrap();
    // The stand-in writes its record as soon as it starts: the scan is running.
    let limit = Instant::now() + Duration::from_secs(60);
    while !repo.record.exists() {
        assert!(Instant::now() < limit, "the scanner never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    let sent = Command::new("kill")
        .arg("-TERM")
        .arg(child.id().to_string())
        .status()
        .unwrap();
    assert!(sent.success());
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < limit, "the run did not end after SIGTERM");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(2), "{status:?}");
    let left: Vec<String> = fs::read_dir(&repo.tmp)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("codebase-secrets-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_gitleaks_variable_of_the_environment_does_not_reach_the_scanner() {
    // The stand-in fails when any `GITLEAKS_*` variable reaches it: the run is a clean pass.
    let repo = Repo::new("gitleaks-env");
    repo.write("a.txt", "nothing\n");
    repo.stage("a.txt");
    let run = repo.run_with(
        &["--staged"],
        &[
            ("GITLEAKS_CONFIG", "/nonexistent"),
            ("GITLEAKS_ENABLE_RULES", "none"),
        ],
    );
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
}

#[test]
fn a_repository_cannot_lower_the_limits_of_the_scan_below_the_defaults() {
    // The configuration asks for a timeout of 1 s; the stand-in takes 2: the scan still ends, as
    // the limit is kept at the default (300 s).
    let repo = Repo::new("limits-floor");
    repo.write(
        ".codebase/config.toml",
        "[limits]\ntimeout_seconds = 1\noutput_mib = 1\n",
    );
    repo.write("a.txt", "nothing\n");
    repo.stage("a.txt");
    let run = repo.run_with(&["--staged"], &[("STANDIN_MODE", "slow")]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
}

#[test]
fn a_scan_of_commits_does_not_say_it_checked_0_files() {
    let repo = Repo::new("commits-no-files");
    repo.commit_clean("a.txt", "one");
    repo.commit_clean("b.txt", "two");
    repo.commit_clean("c.txt", "three");
    let run = repo.run(&["--history"]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(!run.stdout.contains("files checked"), "{}", run.stdout);
    let document = json(&repo.run(&["--history", "--json"]));
    assert_eq!(document["summary"]["files_unknown"], true, "{document}");
    // The staged scope counts the files it was given.
    repo.write("d.txt", "four\n");
    repo.stage("d.txt");
    let staged = json(&repo.run(&["--staged", "--json"]));
    assert_eq!(staged["summary"]["files_unknown"], false, "{staged}");
    assert_eq!(staged["summary"]["files_checked"], 1, "{staged}");
}
