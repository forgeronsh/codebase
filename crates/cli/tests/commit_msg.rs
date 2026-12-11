//! `codebase commit-msg` end to end: the binary, a git repository, and a stand-in for commitlint
//! (`examples/standin_commitlint.rs`) that replays what the real commitlint 21.3.0 printed, as
//! recorded into `tests/fixtures/commit-msg` (by `crates/conventional/tests/fixtures/
//! record-cli.mjs`). No Node: the stand-in is put where the command looks for commitlint, in
//! `node_modules/.bin` of the repository.
//!
//! What these tests hold: a message is accepted only on a verdict that was obtained and read in
//! full, whatever else happens (decision CB-64, the riskiest invariant of CB-85), and the command
//! line gives commitlint Codebase's configuration, never the repository's.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

const ACCEPTED: i32 = 0;
const REFUSED: i32 = 1;
const NO_RESULT: i32 = 2;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/commit-msg")
}

/// The stand-in commitlint, built next to the test binaries as an example of this crate.
fn standin() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let path = exe
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("examples")
        .join(format!(
            "standin_commitlint{}",
            std::env::consts::EXE_SUFFIX
        ));
    assert!(
        path.is_file(),
        "{} is missing: the stand-in is an example, built by `cargo test` \
         (or `cargo build -p codebase-cli --examples`)",
        path.display()
    );
    path
}

/// The file name of commitlint (and of its stand-in) in `node_modules/.bin` or on the `PATH`.
fn commitlint() -> String {
    format!("commitlint{}", std::env::consts::EXE_SUFFIX)
}

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl From<Output> for Run {
    fn from(output: Output) -> Self {
        Self {
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }
}

/// A git repository with the stand-in commitlint in its `node_modules/.bin`, and the folder the
/// stand-in replays from.
struct Repo {
    root: PathBuf,
    replay: PathBuf,
}

impl Repo {
    fn new(test: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("commit-msg")
            .join(test);
        if base.exists() {
            fs::remove_dir_all(&base).unwrap();
        }
        let root = base.join("repo");
        let replay = base.join("replay");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&replay).unwrap();
        let mut git = Command::new("git");
        git.args(["init", "-q"]).current_dir(&root);
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
        ] {
            git.env_remove(name);
        }
        assert!(git.status().unwrap().success());
        let bin = root.join("node_modules/.bin");
        fs::create_dir_all(&bin).unwrap();
        fs::copy(standin(), bin.join(commitlint())).unwrap();
        Self { root, replay }
    }

    /// Makes the stand-in replay the recorded run `name` of `tests/fixtures/commit-msg`.
    fn replays(&self, name: &str) {
        fs::copy(
            fixtures().join(format!("{name}.json")),
            self.replay.join("stdout"),
        )
        .unwrap();
        fs::copy(
            fixtures().join(format!("{name}.exit")),
            self.replay.join("exit"),
        )
        .unwrap();
        // What real commitlint prints when the repository's own configuration is the one it finds.
        fs::copy(
            fixtures().join("valid.json"),
            self.replay.join("stdout-repo-config"),
        )
        .unwrap();
    }

    /// Makes the stand-in print `stdout` with exit code `exit`.
    fn prints(&self, stdout: &str, exit: i32) {
        fs::write(self.replay.join("stdout"), stdout).unwrap();
        fs::write(self.replay.join("exit"), exit.to_string()).unwrap();
    }

    fn stand_in(&self, file: &str, content: &str) {
        fs::write(self.replay.join(file), content).unwrap();
    }

    fn seen(&self, file: &str) -> String {
        fs::read_to_string(self.replay.join(file))
            .unwrap_or_else(|error| panic!("the stand-in did not run, or left no {file}: {error}"))
    }

    fn ran(&self) -> bool {
        self.replay.join("seen.args").exists()
    }

    /// Writes the message file as git does, and returns its path.
    fn message(&self, bytes: &[u8]) -> PathBuf {
        let path = self.root.join(".git/COMMIT_EDITMSG");
        fs::write(&path, bytes).unwrap();
        path
    }

    fn command(&self, args: &[&OsString]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_codebase"));
        command
            .arg("commit-msg")
            .args(args)
            .current_dir(&self.root)
            .env("COMMITLINT_STANDIN", &self.replay)
            .env("NO_COLOR", "1");
        if let Some(parent) = self.root.parent() {
            command.env("GIT_CEILING_DIRECTORIES", parent);
        }
        command
    }

    fn commit_msg(&self, file: &Path) -> Run {
        Run::from(
            self.command(&[&file.as_os_str().to_owned()])
                .output()
                .unwrap(),
        )
    }

    /// Runs git in the repository, as a person with no configuration of their own would.
    fn git(&self, args: &[&str]) -> String {
        let mut git = Command::new("git");
        git.args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .current_dir(&self.root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null");
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_INDEX_FILE",
            "GIT_COMMON_DIR",
        ] {
            git.env_remove(name);
        }
        let output = git.output().unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// Commits `message` with no change, and returns the commit's short hash.
    fn commit(&self, message: &str) -> String {
        self.git(&["commit", "--allow-empty", "-q", "-m", message]);
        self.git(&["rev-parse", "--short", "HEAD"])
    }

    /// Makes the stand-in print `stdout` with exit code `exit` for the message whose first line
    /// is `first_line`.
    fn replays_for(&self, first_line: &str, name: &str) {
        let slug: String = first_line
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        fs::copy(
            fixtures().join(format!("{name}.json")),
            self.replay.join(format!("stdout-for-{slug}")),
        )
        .unwrap();
        fs::copy(
            fixtures().join(format!("{name}.exit")),
            self.replay.join(format!("exit-for-{slug}")),
        )
        .unwrap();
    }

    /// `codebase commit-msg --range RANGE`.
    fn range(&self, range: &str) -> Run {
        let (option, range) = (OsString::from("--range"), OsString::from(range));
        Run::from(self.command(&[&option, &range]).output().unwrap())
    }

    /// How many times the stand-in ran.
    fn calls(&self) -> usize {
        fs::read_to_string(self.replay.join("seen.messages"))
            .unwrap_or_default()
            .matches("---\n")
            .count()
    }

    fn set_limits(&self, limits: &str) {
        let folder = self.root.join(".codebase");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("config.toml"), format!("[limits]\n{limits}\n")).unwrap();
    }
}

fn assert_no_result(run: &Run, needle: &str) {
    assert_eq!(run.code, NO_RESULT, "exit code; stderr: {}", run.stderr);
    assert_eq!(run.stdout, "", "nothing on stdout without a result");
    assert!(
        run.stderr.contains("no verdict on the commit message"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains(needle),
        "{needle:?} not in {}",
        run.stderr
    );
}

#[test]
fn a_message_commitlint_accepts_exits_0() {
    let repo = Repo::new("accepts");
    repo.replays("valid");
    let file = repo.message(b"feat: add parser\n");
    let run = repo.commit_msg(&file);
    assert_eq!(run.code, ACCEPTED, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr, "");
}

#[test]
fn a_message_with_only_warnings_exits_0_and_says_the_warning() {
    let repo = Repo::new("warning");
    repo.replays("warning");
    let file = repo.message(b"feat: x\nbody without a blank line\n");
    let run = repo.commit_msg(&file);
    assert_eq!(run.code, ACCEPTED, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr.contains("warning body-leading-blank"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_message_commitlint_refuses_exits_1_with_the_rule_and_the_text_on_stderr() {
    let repo = Repo::new("refuses");
    repo.replays("refused");
    let file = repo.message(b"Feat: add parser\n");
    let run = repo.commit_msg(&file);
    assert_eq!(run.code, REFUSED, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .contains("error type-case: type must be lower-case"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("error type-enum: type must be one of [build, chore"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("Feat: add parser"), "{}", run.stderr);
}

#[test]
fn commitlint_gets_codebases_configuration_and_the_message_and_nothing_of_the_repository() {
    let repo = Repo::new("command-line");
    repo.replays("refused");
    // The repository's own configuration, in every place commitlint looks for one.
    fs::write(
        repo.root.join("commitlint.config.cjs"),
        "module.exports = { rules: {} };\n",
    )
    .unwrap();
    fs::write(repo.root.join(".commitlintrc.json"), "{\"rules\": {}}\n").unwrap();
    fs::write(
        repo.root.join("package.json"),
        "{\"commitlint\": {\"rules\": {}}}\n",
    )
    .unwrap();
    let file = repo.message(b"Feat: add parser\n");
    let relative = PathBuf::from(".git/COMMIT_EDITMSG");
    let run = repo.commit_msg(&relative);
    // The verdict is commitlint's on Codebase's configuration: the repository's lax one, which
    // the stand-in would apply to a run with no `--config=`, changes nothing.
    assert_eq!(run.code, REFUSED, "{}", run.stderr);
    let args: Vec<String> = repo.seen("seen.args").lines().map(str::to_owned).collect();
    let [config, formatter, edit] = args.as_slice() else {
        panic!("three arguments: {args:?}");
    };
    let config = config.strip_prefix("--config=").unwrap();
    let formatter = formatter.strip_prefix("--format=").unwrap();
    let edit = edit.strip_prefix("--edit=").unwrap();
    // Codebase's files, with Codebase's content, outside the repository.
    assert_eq!(repo.seen("seen.config"), codebase_conventional::CONFIG);
    assert_eq!(
        repo.seen("seen.formatter"),
        codebase_conventional::FORMATTER
    );
    assert!(Path::new(config).is_absolute() && Path::new(formatter).is_absolute());
    assert!(!Path::new(config).starts_with(&repo.root), "{config}");
    assert!(!Path::new(formatter).starts_with(&repo.root), "{formatter}");
    assert!(config.ends_with(codebase_conventional::CONFIG_FILE));
    assert!(formatter.ends_with(codebase_conventional::FORMATTER_FILE));
    // The message, by its absolute path, and what the stand-in read there.
    assert!(Path::new(edit).is_absolute(), "{edit}");
    assert!(Path::new(edit).ends_with(".git/COMMIT_EDITMSG"), "{edit}");
    assert_eq!(repo.seen("seen.message"), "Feat: add parser\n");
    assert_eq!(fs::read(&file).unwrap(), b"Feat: add parser\n");
    // It runs in the folder it was started from, so that config-conventional is found from it.
    assert_eq!(
        fs::canonicalize(repo.seen("seen.cwd")).unwrap(),
        fs::canonicalize(&repo.root).unwrap()
    );
    // The files it gave are gone with the run.
    assert!(!Path::new(config).exists(), "{config} is left behind");
    assert!(!Path::new(formatter).exists());
}

#[test]
fn without_the_configuration_flag_the_stand_in_would_accept_which_the_test_above_rules_out() {
    // The stand-in models commitlint: with no `--config=` it gives the repository's verdict.
    // This keeps the previous test honest: if the command forgot the flag, it would see exit 0.
    let repo = Repo::new("model");
    repo.replays("refused");
    let output = Command::new(repo.root.join("node_modules/.bin").join(commitlint()))
        .args(["--edit=x"])
        .env("COMMITLINT_STANDIN", &repo.replay)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("\"valid\":true"));
}

#[test]
fn commitlint_is_found_on_the_path_when_the_repository_does_not_install_it() {
    let repo = Repo::new("path");
    repo.replays("refused");
    fs::remove_dir_all(repo.root.join("node_modules")).unwrap();
    let bin = repo.root.parent().unwrap().join("path-bin");
    fs::create_dir_all(&bin).unwrap();
    fs::copy(standin(), bin.join(commitlint())).unwrap();
    let file = repo.message(b"Feat: add parser\n");
    let mut command = repo.command(&[&file.as_os_str().to_owned()]);
    command.env("PATH", &bin);
    let run = Run::from(command.output().unwrap());
    assert_eq!(run.code, REFUSED, "{}", run.stderr);
}

#[test]
fn commitlint_not_found_is_no_result_and_never_an_acceptance() {
    let repo = Repo::new("not-found");
    fs::remove_dir_all(repo.root.join("node_modules")).unwrap();
    let empty = repo.root.parent().unwrap().join("empty-path");
    fs::create_dir_all(&empty).unwrap();
    let file = repo.message(b"feat: add parser\n");
    let mut command = repo.command(&[&file.as_os_str().to_owned()]);
    command.env("PATH", &empty);
    let run = Run::from(command.output().unwrap());
    assert_no_result(&run, "cannot be found");
    assert!(run.stderr.contains("commitlint"), "{}", run.stderr);
}

#[test]
fn a_commitlint_installed_above_the_repository_is_not_the_repository_own() {
    // A checkout that holds this repository, and ran `npm ci`: its commitlint is not found.
    let repo = Repo::new("above");
    repo.replays("valid");
    fs::remove_dir_all(repo.root.join("node_modules")).unwrap();
    let above = repo.root.parent().unwrap().join("node_modules/.bin");
    fs::create_dir_all(&above).unwrap();
    fs::copy(standin(), above.join(commitlint())).unwrap();
    let empty = repo.root.parent().unwrap().join("empty-path");
    fs::create_dir_all(&empty).unwrap();
    let file = repo.message(b"feat: add parser\n");
    let mut command = repo.command(&[&file.as_os_str().to_owned()]);
    command.env("PATH", &empty);
    let run = Run::from(command.output().unwrap());
    assert_no_result(&run, "cannot be found");
    assert!(!repo.ran(), "the commitlint above the repository ran");
}

#[test]
fn with_no_git_folder_above_only_the_current_folder_is_searched() {
    // No repository: nothing says where one would end, so a commitlint of a parent folder is
    // not the repository's own and is not found. The folder is outside this checkout, whose own
    // `.git` would bound the search.
    let base = std::env::temp_dir().join(format!("codebase-no-git-{}", std::process::id()));
    drop(fs::remove_dir_all(&base));
    let sub = base.join("sub");
    fs::create_dir_all(&sub).unwrap();
    let above = base.join("node_modules/.bin");
    fs::create_dir_all(&above).unwrap();
    fs::copy(standin(), above.join(commitlint())).unwrap();
    let replay = base.join("replay");
    fs::create_dir_all(&replay).unwrap();
    fs::copy(fixtures().join("valid.json"), replay.join("stdout")).unwrap();
    let empty = base.join("empty-path");
    fs::create_dir_all(&empty).unwrap();
    let file = base.join("MSG");
    fs::write(&file, b"feat: add parser\n").unwrap();
    let run = Run::from(
        Command::new(env!("CARGO_BIN_EXE_codebase"))
            .arg("commit-msg")
            .arg(&file)
            .current_dir(&sub)
            .env("PATH", &empty)
            .env_remove("GIT_DIR")
            .output()
            .unwrap(),
    );
    drop(fs::remove_dir_all(&base));
    assert_no_result(&run, "cannot be found");
}

#[cfg(unix)]
#[test]
fn commitlint_that_cannot_be_started_is_no_result() {
    let repo = Repo::new("not-started");
    let program = repo.root.join("node_modules/.bin").join(commitlint());
    fs::remove_file(&program).unwrap();
    fs::write(&program, "#!/bin/sh\n").unwrap();
    // A file that is no program: no execute bit.
    let file = repo.message(b"feat: add parser\n");
    let run = repo.commit_msg(&file);
    assert_no_result(&run, "cannot be started");
}

#[test]
fn a_message_file_that_cannot_be_read_is_no_result() {
    let repo = Repo::new("unreadable");
    repo.replays("valid");
    let missing = repo.root.join(".git/NOPE");
    assert_no_result(&repo.commit_msg(&missing), "cannot be read");
    // A folder is no message.
    assert_no_result(&repo.commit_msg(&repo.root.join(".git")), "cannot be read");
    assert!(!repo.ran(), "commitlint ran without a message to check");
}

#[test]
fn a_message_that_is_not_utf_8_is_no_result_and_commitlint_never_sees_it() {
    let repo = Repo::new("not-utf-8");
    repo.replays("valid");
    let file = repo.message(b"feat: ab\xe9 \xff\n");
    assert_no_result(&repo.commit_msg(&file), "not UTF-8");
    assert!(!repo.ran(), "commitlint ran on a message that is not text");
}

#[test]
fn an_empty_message_is_no_result_because_commitlint_lints_nothing_and_says_so_with_exit_0() {
    let repo = Repo::new("empty");
    repo.replays("nothing");
    let file = repo.message(b"");
    // commitlint 21.3.0 exits with 0 and a report with no result for it.
    assert_eq!(repo.seen_exit_of_replay().trim(), "0");
    assert_no_result(&repo.commit_msg(&file), "empty");
}

impl Repo {
    fn seen_exit_of_replay(&self) -> String {
        fs::read_to_string(self.replay.join("exit")).unwrap()
    }
}

#[test]
fn an_exit_code_that_does_not_mean_it_ran_to_the_end_is_no_result_whatever_it_printed() {
    let repo = Repo::new("exit-code");
    let valid = fs::read_to_string(fixtures().join("valid.json")).unwrap();
    let file = repo.message(b"feat: add parser\n");
    // 9 is commitlint's code for a configuration with no rules, 2 and 3 are `--strict`, 127 and
    // 255 are what a shell or a crash gives.
    for code in [2, 3, 9, 127, 255] {
        repo.prints(&valid, code);
        assert_no_result(&repo.commit_msg(&file), "exited with code");
    }
}

#[test]
fn exit_code_1_with_no_report_is_no_result_and_shows_what_commitlint_said() {
    // What commitlint does when its configuration, its formatter or the message file is missing,
    // and when it does not know an option: exit code 1, nothing on stdout.
    let repo = Repo::new("exit-1-no-report");
    repo.prints("", 1);
    repo.stand_in(
        "stderr",
        "Error: Cannot find module '@commitlint/config-conventional'\n",
    );
    let file = repo.message(b"feat: add parser\n");
    let run = repo.commit_msg(&file);
    assert_no_result(&run, "printed nothing on stdout");
    assert!(
        run.stderr
            .contains("Cannot find module '@commitlint/config-conventional'"),
        "{}",
        run.stderr
    );
}

#[test]
fn output_that_cannot_be_read_in_full_is_no_result() {
    let repo = Repo::new("unreadable-output");
    let valid = fs::read_to_string(fixtures().join("valid.json")).unwrap();
    let file = repo.message(b"feat: add parser\n");
    for (stdout, exit) in [
        ("All good.\n".to_owned(), 0),
        (valid[..valid.len() / 2].to_owned(), 0),
        (format!("{valid}{valid}"), 0),
        ("\u{0}".to_owned(), 0),
    ] {
        repo.prints(&stdout, exit);
        assert_no_result(&repo.commit_msg(&file), "cannot be read");
    }
    // Not UTF-8.
    fs::write(repo.replay.join("stdout"), b"\xff\xfe{}").unwrap();
    assert_no_result(&repo.commit_msg(&file), "not UTF-8");
}

#[test]
fn a_report_that_contradicts_its_exit_code_is_no_result() {
    let repo = Repo::new("contradiction");
    let refused = fs::read_to_string(fixtures().join("refused.json")).unwrap();
    let valid = fs::read_to_string(fixtures().join("valid.json")).unwrap();
    let file = repo.message(b"Feat: add parser\n");
    // Errors in the report, exit code 0.
    repo.prints(&refused, 0);
    assert_no_result(&repo.commit_msg(&file), "contradicts");
    // Exit code 1, and a report with nothing wrong.
    repo.prints(&valid, 1);
    assert_no_result(&repo.commit_msg(&file), "contradicts");
}

#[test]
fn a_commitlint_that_does_not_end_in_time_is_stopped_and_gives_no_result() {
    let repo = Repo::new("timeout");
    repo.set_limits("timeout_seconds = 1");
    repo.stand_in("mode", "hang");
    let file = repo.message(b"feat: add parser\n");
    let started = Instant::now();
    let run = repo.commit_msg(&file);
    assert_no_result(&run, "did not end within the timeout of 1 s");
    assert!(started.elapsed() < Duration::from_secs(30));
}

#[test]
fn a_commitlint_that_prints_past_the_output_limit_is_stopped_and_gives_no_result() {
    let repo = Repo::new("output-limit");
    repo.set_limits("output_mib = 1");
    repo.stand_in("mode", "flood");
    let file = repo.message(b"feat: add parser\n");
    let run = repo.commit_msg(&file);
    assert_no_result(&run, "output limit of 1 MiB");
}

#[test]
fn a_configuration_of_limits_that_cannot_be_read_is_no_result() {
    let repo = Repo::new("bad-limits");
    repo.replays("valid");
    repo.set_limits("timeout_seconds = \"soon\"");
    let file = repo.message(b"feat: add parser\n");
    assert_no_result(&repo.commit_msg(&file), "config.toml");
    assert!(!repo.ran());
}

#[test]
fn a_lot_of_stderr_does_not_change_the_verdict() {
    let repo = Repo::new("noise");
    repo.replays("refused");
    repo.stand_in("mode", "noise");
    let file = repo.message(b"Feat: add parser\n");
    let run = repo.commit_msg(&file);
    assert_eq!(run.code, REFUSED);
}

#[test]
fn the_command_takes_one_message_file_and_nothing_else() {
    let repo = Repo::new("usage");
    repo.replays("valid");
    let file = repo.message(b"feat: add parser\n");
    let path = file.as_os_str().to_owned();
    let none = Run::from(repo.command(&[]).output().unwrap());
    assert_eq!(none.code, NO_RESULT);
    assert!(
        none.stderr.contains("usage: codebase commit-msg FILE"),
        "{}",
        none.stderr
    );
    let two = Run::from(repo.command(&[&path, &path]).output().unwrap());
    assert_eq!(two.code, NO_RESULT);
    let option = OsString::from("--strict");
    let flag = Run::from(repo.command(&[&option]).output().unwrap());
    assert_eq!(flag.code, NO_RESULT);
    assert!(!repo.ran());
}

/// A repository with a first commit, which the ranges start after, and the stand-in accepting
/// every message but the ones a test says otherwise.
fn repo_with_base(test: &str) -> (Repo, String) {
    let repo = Repo::new(test);
    repo.replays("valid");
    let base = repo.commit("chore: first");
    (repo, base)
}

#[test]
fn a_range_with_one_malformed_message_exits_1_and_names_that_commit_and_the_rule() {
    let (repo, base) = repo_with_base("range-refused");
    let first = repo.commit("feat: add lexer");
    let bad = repo.commit("Feat: add parser");
    let last = repo.commit("fix: handle eof");
    repo.replays_for("Feat: add parser", "refused");
    let run = repo.range(&format!("{base}..HEAD"));
    assert_eq!(run.code, REFUSED, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .contains(&format!("commit {bad} refused by commitlint (2 errors)")),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("error type-case: type must be lower-case"),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("Feat: add parser"), "{}", run.stderr);
    // The commits that hold are not named, and every message of the range was checked.
    assert!(!run.stderr.contains(&first) && !run.stderr.contains(&last));
    assert_eq!(repo.calls(), 3);
}

#[test]
fn a_range_of_valid_messages_exits_0_and_says_nothing() {
    let (repo, base) = repo_with_base("range-valid");
    repo.commit("feat: add lexer");
    repo.commit("fix: handle eof");
    let run = repo.range(&format!("{base}..HEAD"));
    assert_eq!(run.code, ACCEPTED, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr, "");
    assert_eq!(repo.calls(), 2);
}

#[test]
fn the_commits_before_the_range_are_not_checked() {
    let (repo, _) = repo_with_base("range-before");
    repo.replays_for("chore: first", "refused");
    let base = repo.commit("feat: add lexer");
    repo.commit("fix: handle eof");
    let run = repo.range(&format!("{base}..HEAD"));
    assert_eq!(run.code, ACCEPTED, "{}", run.stderr);
    assert_eq!(repo.calls(), 1);
}

#[test]
fn every_commit_is_given_to_commitlint_as_its_own_message_oldest_first() {
    let (repo, base) = repo_with_base("range-messages");
    repo.commit("feat: add lexer\n\nThe body of the first.");
    repo.commit("fix: handle eof");
    let run = repo.range(&format!("{base}..HEAD"));
    assert_eq!(run.code, ACCEPTED, "{}", run.stderr);
    assert_eq!(
        repo.seen("seen.messages"),
        "---\nfeat: add lexer\n\nThe body of the first.\n\n---\nfix: handle eof\n\n"
    );
    let args = repo.seen("seen.args");
    assert!(args.contains("--config="), "{args}");
}

#[test]
fn merge_commits_in_the_range_are_skipped() {
    let (repo, base) = repo_with_base("range-merge");
    repo.git(&["checkout", "-q", "-b", "side"]);
    repo.commit("feat: on the side");
    repo.git(&["checkout", "-q", "-"]);
    repo.commit("fix: on main");
    // A message commitlint would refuse, which no run may see.
    repo.git(&["merge", "-q", "--no-ff", "-m", "bad merge message", "side"]);
    repo.replays_for("bad merge message", "refused");
    let run = repo.range(&format!("{base}..HEAD"));
    assert_eq!(run.code, ACCEPTED, "{}", run.stderr);
    assert_eq!(run.stderr, "");
    assert!(!repo.seen("seen.messages").contains("bad merge message"));
    assert_eq!(repo.calls(), 2);
}

#[test]
fn every_refused_commit_is_named_not_only_the_first() {
    let (repo, base) = repo_with_base("range-two-refused");
    let one = repo.commit("Feat: add parser");
    repo.commit("fix: handle eof");
    let two = repo.commit("Fix: stuff");
    repo.replays_for("Feat: add parser", "refused");
    repo.replays_for("Fix: stuff", "refused");
    let run = repo.range(&format!("{base}..HEAD"));
    assert_eq!(run.code, REFUSED, "{}", run.stderr);
    for hash in [&one, &two] {
        assert!(
            run.stderr.contains(&format!("commit {hash} refused")),
            "{}",
            run.stderr
        );
    }
    assert!(
        run.stderr
            .contains("codebase: 3 commits checked, 2 refused, 0 without a verdict"),
        "{}",
        run.stderr
    );
}

#[test]
fn a_commit_without_a_verdict_is_named_and_the_range_is_never_accepted() {
    let (repo, base) = repo_with_base("range-no-verdict");
    repo.commit("feat: add lexer");
    let broken = repo.commit("fix: handle eof");
    // commitlint ending with exit code 9 on that one message.
    repo.replays_for("fix: handle eof", "valid");
    fs::write(repo.replay.join("exit-for-fix__handle_eof"), "9").unwrap();
    let run = repo.range(&format!("{base}..HEAD"));
    assert_eq!(run.code, NO_RESULT, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr
            .contains(&format!("no verdict on commit {broken}")),
        "{}",
        run.stderr
    );
}

#[test]
fn a_refused_commit_and_one_without_a_verdict_exit_1_and_both_are_named() {
    let (repo, base) = repo_with_base("range-both");
    let broken = repo.commit("fix: handle eof");
    let bad = repo.commit("Feat: add parser");
    repo.replays_for("fix: handle eof", "valid");
    fs::write(repo.replay.join("exit-for-fix__handle_eof"), "9").unwrap();
    repo.replays_for("Feat: add parser", "refused");
    let run = repo.range(&format!("{base}..HEAD"));
    assert_eq!(run.code, REFUSED, "{}", run.stderr);
    assert!(run.stderr.contains(&format!("commit {bad} refused")));
    assert!(
        run.stderr
            .contains(&format!("no verdict on commit {broken}"))
    );
}

#[test]
fn a_commit_message_in_another_encoding_reaches_commitlint_as_utf_8() {
    let (repo, base) = repo_with_base("range-latin1");
    let file = repo.root.join("message.txt");
    fs::write(&file, b"feat: a\xe9b\n").unwrap();
    repo.git(&[
        "-c",
        "i18n.commitEncoding=ISO-8859-1",
        "commit",
        "--allow-empty",
        "-q",
        "-F",
        "message.txt",
    ]);
    let run = repo.range(&format!("{base}..HEAD"));
    assert_eq!(run.code, ACCEPTED, "{}", run.stderr);
    assert_eq!(repo.seen("seen.messages"), "---\nfeat: a\u{e9}b\n\n");
}

#[test]
fn a_range_with_no_commit_to_check_exits_0_and_says_so() {
    let (repo, _) = repo_with_base("range-empty");
    let run = repo.range("HEAD..HEAD");
    assert_eq!(run.code, ACCEPTED, "{}", run.stderr);
    assert!(
        run.stderr.contains("no commit to check in HEAD..HEAD"),
        "{}",
        run.stderr
    );
    assert!(!repo.ran());
}

#[test]
fn a_range_git_cannot_list_is_no_verdict() {
    let (repo, _) = repo_with_base("range-unknown");
    let run = repo.range("no-such-branch..HEAD");
    assert_eq!(run.code, NO_RESULT, "{}", run.stderr);
    assert_eq!(run.stdout, "");
    assert!(
        run.stderr.contains("no-such-branch..HEAD"),
        "{}",
        run.stderr
    );
    assert!(!repo.ran());
}

#[test]
fn outside_a_repository_a_range_is_no_verdict() {
    let repo = Repo::new("range-no-repo");
    fs::remove_dir_all(repo.root.join(".git")).unwrap();
    let run = repo.range("HEAD~1..HEAD");
    assert_eq!(run.code, NO_RESULT, "{}", run.stderr);
    assert!(!repo.ran());
}

#[test]
fn a_range_is_a_pair_of_revisions_and_never_the_whole_history() {
    let (repo, _) = repo_with_base("range-form");
    repo.commit("feat: add lexer");
    for form in ["HEAD", "", "--all", "..", "HEAD.."] {
        let run = repo.range(form);
        assert_eq!(run.code, NO_RESULT, "{form:?}: {}", run.stderr);
        assert!(
            run.stderr.contains("usage: codebase commit-msg"),
            "{form:?}"
        );
    }
    assert!(!repo.ran());
}

#[test]
fn a_range_and_a_file_together_are_a_usage_error() {
    let (repo, base) = repo_with_base("range-and-file");
    let file = repo.message(b"feat: x\n");
    let args: Vec<OsString> = [
        "--range".into(),
        format!("{base}..HEAD").into(),
        file.into_os_string(),
    ]
    .into();
    let refs: Vec<&OsString> = args.iter().collect();
    let run = Run::from(repo.command(&refs).output().unwrap());
    assert_eq!(run.code, NO_RESULT, "{}", run.stderr);
    let alone = Run::from(
        repo.command(&[&OsString::from("--range")])
            .output()
            .unwrap(),
    );
    assert_eq!(alone.code, NO_RESULT);
    assert!(!repo.ran());
}

#[test]
fn a_range_with_no_commitlint_is_no_verdict_once_and_not_once_per_commit() {
    let (repo, base) = repo_with_base("range-not-found");
    repo.commit("feat: add lexer");
    repo.commit("fix: handle eof");
    fs::remove_dir_all(repo.root.join("node_modules")).unwrap();
    let mut command = repo.command(&[
        &OsString::from("--range"),
        &OsString::from(format!("{base}..HEAD")),
    ]);
    command.env("PATH", repo.root.parent().unwrap().join("empty-path"));
    let run = Run::from(command.output().unwrap());
    assert_eq!(run.code, NO_RESULT, "{}", run.stderr);
    assert_eq!(
        run.stderr.matches("cannot be found").count(),
        1,
        "{}",
        run.stderr
    );
}
