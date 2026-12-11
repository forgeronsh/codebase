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
