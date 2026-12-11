//! `codebase lint` end to end: the binary, a fixture repository, and two stand-in providers
//! (`examples/standin_json.rs` and `examples/standin_lines.rs`) that print two different native
//! formats. Between the runs of a comparison only `.codebase/` changes.
//!
//! The stand-ins are examples of this crate: `cargo test` and `cargo nextest run` build them
//! next to the test binaries, and the tests put their folder first in `PATH`. The repositories
//! are copied under `CARGO_TARGET_TMPDIR`, so a run leaves the clone untouched.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const PROVIDERS: [&str; 2] = ["json", "lines"];

/// A provider's name, replaced in the outputs being compared.
const SOMEONE: &str = "PROVIDER";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lint")
}

/// The folder cargo builds this crate's examples in: next to the folder of this test binary.
fn standins() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let folder = exe
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("examples");
    let probe = folder.join(format!("standin_json{}", std::env::consts::EXE_SUFFIX));
    assert!(
        probe.is_file(),
        "{} is missing: the stand-in providers are examples, built by `cargo test` \
         (or `cargo build -p codebase-cli --examples`)",
        probe.display()
    );
    folder
}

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

/// A copy of the fixture repository `fixture`, its `.codebase/` the adapters of `provider`.
struct Repo {
    root: PathBuf,
    provider: &'static str,
}

impl Repo {
    /// A real git repository, as `git init` makes it: the run has a selection.
    fn new(test: &str, fixture: &str, provider: &'static str) -> Self {
        Self::make(test, fixture, provider, true)
    }

    /// A folder with an empty `.git`, which git does not take for a repository: the files cannot
    /// be listed, and the run has no selection.
    fn outside_git(test: &str, fixture: &str, provider: &'static str) -> Self {
        Self::make(test, fixture, provider, false)
    }

    fn make(test: &str, fixture: &str, provider: &'static str, real: bool) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("lint")
            .join(format!("{test}-{fixture}-{provider}"));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        copy_tree(&fixtures().join(fixture), &root);
        copy_tree(
            &fixtures().join("adapters").join(provider),
            &root.join(".codebase"),
        );
        // A repository of its own: the search for `.codebase` stops here.
        if real {
            git(&root, &["init", "-q"]);
        } else {
            fs::create_dir(root.join(".git")).unwrap();
        }
        Self { root, provider }
    }

    fn adapter_path(&self) -> PathBuf {
        self.root
            .join(".codebase/adapters")
            .join(format!("{}-standin.toml", self.provider))
    }

    /// Rewrites the adapter: only `.codebase/` changes.
    fn edit_adapter(&self, from: &str, to: &str) {
        let path = self.adapter_path();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{from} not in {text}");
        fs::write(&path, text.replace(from, to)).unwrap();
    }

    fn misbehave(&self, how: &str) {
        self.edit_adapter(
            "check = [\"--check\"]",
            &format!("check = [\"--check\", \"--misbehave={how}\"]"),
        );
    }

    /// Sets the limits of a run in the configuration.
    fn set_limits(&self, limits: &str) {
        let path = self.root.join(".codebase/config.toml");
        let mut text = fs::read_to_string(&path).unwrap();
        text.push_str("\n[limits]\n");
        text.push_str(limits);
        text.push('\n');
        fs::write(&path, text).unwrap();
    }

    fn provider_name(&self) -> String {
        format!("standin-{}", self.provider)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut path = OsString::from(standins());
        if let Some(rest) = std::env::var_os("PATH") {
            let mut all = vec![standins()];
            all.extend(std::env::split_paths(&rest));
            path = std::env::join_paths(all).unwrap();
        }
        let mut command = Command::new(env!("CARGO_BIN_EXE_codebase"));
        command
            .arg("lint")
            .args(args)
            .current_dir(&self.root)
            .env("PATH", path)
            .env("NO_COLOR", "1")
            .env_remove("FORCE_COLOR")
            .env_remove("CLICOLOR_FORCE");
        // The copy lives under the clone, so git would find the clone's repository above a folder
        // that holds no repository of its own.
        if let Some(parent) = self.root.parent() {
            command.env("GIT_CEILING_DIRECTORIES", parent);
        }
        command
    }

    fn lint(&self, args: &[&str]) -> Run {
        Run::from(self.command(args).output().unwrap())
    }

    /// Runs lint, but gives up on it past `limit`: kills it and returns `None`, so that a lint
    /// that never returns fails the test instead of hanging it.
    fn lint_within(&self, args: &[&str], limit: Duration) -> Option<Run> {
        let mut child = self
            .command(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + limit;
        while child.try_wait().unwrap().is_none() {
            if Instant::now() > deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Some(Run::from(child.wait_with_output().unwrap()))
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

/// The JSON document with the provider's name replaced and the duration, a measure, set to 0.
fn json_shape(run: &Run, provider: &str) -> serde_json::Value {
    let mut document: serde_json::Value =
        serde_json::from_str(&run.stdout.replace(provider, SOMEONE))
            .unwrap_or_else(|error| panic!("not JSON ({error}): {}", run.stdout));
    document["summary"]["duration_ms"] = serde_json::Value::from(0);
    document
}

/// The terminal view with the provider's name replaced and the duration, a measure, removed.
fn view_shape(run: &Run, provider: &str) -> String {
    let stdout = run.stdout.replace(provider, SOMEONE);
    let mut shape = String::new();
    for line in stdout.lines() {
        match line.find(" checked in ") {
            Some(at) => {
                shape.push_str(line.get(..at).unwrap());
                shape.push_str(" checked in <duration>");
            }
            None => shape.push_str(line),
        }
        shape.push('\n');
    }
    format!(
        "{shape}--- stderr\n{}",
        run.stderr.replace(provider, SOMEONE)
    )
}

#[test]
fn either_provider_gives_the_same_exit_code_json_and_view() {
    for fixture in ["clean", "warnings", "findings"] {
        let mut json = Vec::new();
        let mut views = Vec::new();
        for provider in PROVIDERS {
            let repo = Repo::new("same", fixture, provider);
            let run = repo.lint(&["--json"]);
            assert!(run.stderr.is_empty(), "{provider}: {}", run.stderr);
            json.push((run.code, json_shape(&run, &repo.provider_name())));
            let run = repo.lint(&[]);
            views.push((run.code, view_shape(&run, &repo.provider_name())));
        }
        assert_eq!(json[0], json[1], "{fixture}: JSON");
        assert_eq!(views[0], views[1], "{fixture}: terminal view");
        assert_eq!(json[0].0, views[0].0, "{fixture}: exit code");
    }
}

#[test]
fn the_result_is_what_the_provider_found() {
    let repo = Repo::new("found", "findings", "json");
    let run = repo.lint(&["--json"]);
    let document = json_shape(&run, &repo.provider_name());
    assert_eq!(document["schema"], "codebase.diagnostics/v1");
    assert_eq!(document["summary"]["files_checked"], 3);
    let found: Vec<(String, String, String, u64)> = document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            (
                diagnostic["rule"].as_str().unwrap().to_owned(),
                diagnostic["severity"].as_str().unwrap().to_owned(),
                diagnostic["location"]["path"].as_str().unwrap().to_owned(),
                diagnostic["location"]["line"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("no-todo".into(), "warning".into(), "README.txt".into(), 2),
            ("no-fixme".into(), "error".into(), "src/app.txt".into(), 2),
        ]
    );
    let view = repo.lint(&[]);
    assert!(
        view.stdout
            .contains("let name = \"app\"; // FIXME the name"),
        "the excerpt comes from the file: {}",
        view.stdout
    );
}

#[test]
fn a_finding_on_a_file_git_ignores_is_dropped_and_outside_git_nothing_is_dropped() {
    for provider in PROVIDERS {
        let found = |repo: &Repo| -> Vec<String> {
            fs::write(repo.root.join(".gitignore"), "build.txt\n").unwrap();
            fs::write(repo.root.join("build.txt"), "// FIXME generated\n").unwrap();
            let run = repo.lint(&["--json"]);
            serde_json::from_str::<serde_json::Value>(&run.stdout).unwrap()["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| d["location"]["path"].as_str().unwrap().to_owned())
                .collect()
        };
        let in_git = found(&Repo::new("ignored", "findings", provider));
        assert!(
            !in_git.contains(&"build.txt".to_owned()),
            "{provider}: {in_git:?}"
        );
        assert!(
            in_git.contains(&"src/app.txt".to_owned()),
            "{provider}: {in_git:?}"
        );
        // Without a repository there is no selection and nothing is filtered.
        let outside = found(&Repo::outside_git("ignored", "findings", provider));
        assert!(
            outside.contains(&"build.txt".to_owned()),
            "{provider}: {outside:?}"
        );
    }
}

/// A path under the root that is a link to a file outside it: the provider follows the link and
/// reports a finding, but the file is not read for an excerpt.
#[cfg(unix)]
#[test]
fn a_link_leaving_the_root_gets_no_excerpt() {
    for provider in PROVIDERS {
        let repo = Repo::outside_git("link", "findings", provider);
        let outside = repo.root.with_extension("outside.txt");
        fs::write(
            &outside,
            "let secret = 1;\n// FIXME outside-the-root-secret\n",
        )
        .unwrap();
        let app = repo.root.join("src/app.txt");
        fs::remove_file(&app).unwrap();
        std::os::unix::fs::symlink(&outside, &app).unwrap();
        let view = repo.lint(&[]);
        assert_eq!(view.code, Some(1), "{provider}: {view:?}");
        assert!(view.stdout.contains("src/app.txt"), "{provider}: {view:?}");
        assert!(
            !view.stdout.contains("outside-the-root-secret"),
            "{provider}: {view:?}"
        );
        assert!(
            view.stdout.contains("excerpt refused"),
            "{provider}: {view:?}"
        );
        // A link that stays under the root is read like any file.
        fs::remove_file(&app).unwrap();
        std::os::unix::fs::symlink("util.txt", &app).unwrap();
        let inside = repo.lint(&[]);
        assert!(
            !inside.stdout.contains("excerpt refused"),
            "{provider}: {inside:?}"
        );
    }
}

#[test]
fn exit_code_is_zero_when_clean_and_one_with_errors_for_both_providers() {
    for provider in PROVIDERS {
        for (fixture, code, ok) in [
            ("clean", 0, true),
            ("warnings", 0, true),
            ("findings", 1, false),
        ] {
            let repo = Repo::new("exit", fixture, provider);
            let run = repo.lint(&["--json"]);
            assert_eq!(run.code, Some(code), "{provider} {fixture}: {run:?}");
            let document = json_shape(&run, &repo.provider_name());
            assert_eq!(document["ok"], ok, "{provider} {fixture}");
            assert_eq!(document["exit"], code, "{provider} {fixture}");
            assert_eq!(repo.lint(&[]).code, Some(code), "{provider} {fixture}");
        }
    }
}

/// What the provider did wrong never gives a result: exit code 2, nothing on stdout, and an
/// error naming the adapter and the command.
fn assert_refused(repo: &Repo, run: &Run, command: &str, says: &str) {
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "no result may be printed: {run:?}");
    let adapter = format!("adapter `{}-standin`", repo.provider);
    for expected in [adapter.as_str(), command, says] {
        assert!(run.stderr.contains(expected), "{expected:?} in {run:?}");
    }
    assert!(!run.stderr.contains("panicked"), "{run:?}");
    assert!(!run.stderr.contains('\u{1b}'), "{run:?}");
}

#[test]
fn a_misbehaving_provider_is_an_error_never_a_result() {
    for provider in PROVIDERS {
        for fixture in ["clean", "findings"] {
            for (how, says) in [
                ("truncate", "cannot be read"),
                ("empty", "printed nothing"),
                ("garbage", "cannot be read"),
                ("crash", "only 0 (nothing found) and 1 (findings)"),
                ("exit-three", "exited with code 3"),
                ("not-utf8", "not UTF-8"),
            ] {
                let repo = Repo::new(&format!("misbehave-{how}"), fixture, provider);
                repo.misbehave(how);
                let command = format!("`standin_{provider} --check --misbehave={how}`");
                for args in [&["--json"][..], &[]] {
                    let run = repo.lint(args);
                    assert_refused(&repo, &run, &command, says);
                }
            }
        }
    }
}

#[test]
fn a_provider_that_crashes_shows_what_it_said() {
    let repo = Repo::new("crash-stderr", "clean", "lines");
    repo.misbehave("crash");
    let run = repo.lint(&[]);
    assert!(
        run.stderr.contains("stand-in: internal error, aborting"),
        "{run:?}"
    );
}

#[test]
fn a_provider_that_cannot_be_found_is_an_error() {
    for provider in PROVIDERS {
        let repo = Repo::new("missing", "clean", provider);
        repo.edit_adapter(
            &format!("executable = \"standin_{provider}\""),
            "executable = \"standin_nowhere\"",
        );
        let run = repo.lint(&["--json"]);
        assert_refused(&repo, &run, "`standin_nowhere --check`", "cannot be found");
    }
}

#[test]
fn text_injected_by_a_provider_stays_data() {
    // In JSON the forged end is a string: one more finding, the run fails, and the terminal
    // receives no escape.
    let repo = Repo::new("inject", "clean", "json");
    repo.misbehave("inject");
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = json_shape(&run, &repo.provider_name());
    assert_eq!(document["ok"], false);
    let view = repo.lint(&[]);
    assert_eq!(view.code, Some(1), "{view:?}");
    assert!(!view.stdout.contains('\u{1b}'), "{view:?}");
    assert!(!view.stdout.contains("no findings"), "{view:?}");

    // In lines the forged end breaks the record: the output cannot be read.
    let repo = Repo::new("inject", "clean", "lines");
    repo.misbehave("inject");
    let run = repo.lint(&["--json"]);
    assert_refused(
        &repo,
        &run,
        "`standin_lines --check --misbehave=inject`",
        "cannot be read",
    );
}

#[test]
fn an_adapter_without_check_is_refused_before_anything_runs() {
    let repo = Repo::new("no-check", "findings", "json");
    repo.edit_adapter(
        "capabilities = [\"check\", \"position\", \"rule\"]\ncheck = [\"--check\"]",
        "capabilities = [\"position\", \"rule\"]",
    );
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(
        run.stderr
            .contains("does not declare the capability `check`"),
        "{run:?}"
    );
}

#[test]
fn an_unknown_option_is_refused() {
    let repo = Repo::new("usage", "clean", "json");
    let run = repo.lint(&["--frobnicate"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("`--frobnicate`"), "{run:?}");
}

/// How long past its timeout a run may take to end: the stop, the reaping, and a slow machine.
const MARGIN: Duration = Duration::from_secs(4);

fn timed_lint(repo: &Repo, args: &[&str]) -> (Run, Duration) {
    let started = Instant::now();
    let run = repo.lint(args);
    (run, started.elapsed())
}

#[test]
fn a_provider_that_prints_past_the_output_limit_is_stopped_at_the_limit() {
    // The stand-in prints without end: only a reader that stops at the limit returns, and it
    // returns long before the timeout.
    for provider in PROVIDERS {
        let repo = Repo::new("flood", "clean", provider);
        repo.misbehave("flood");
        repo.set_limits("timeout_seconds = 120\noutput_mib = 1");
        let command = format!("`standin_{provider} --check --misbehave=flood`");
        for args in [&["--json"][..], &[]] {
            let (run, took) = timed_lint(&repo, args);
            assert_refused(&repo, &run, &command, "output limit of 1 MiB");
            assert!(!run.stderr.contains("timeout"), "{run:?}");
            assert!(took < Duration::from_secs(60), "took {took:?}: {run:?}");
        }
    }
}

#[test]
fn a_provider_that_runs_past_the_timeout_is_stopped() {
    for provider in PROVIDERS {
        let repo = Repo::new("hang", "clean", provider);
        repo.misbehave("hang");
        repo.set_limits("timeout_seconds = 1");
        let command = format!("`standin_{provider} --check --misbehave=hang`");
        let (run, took) = timed_lint(&repo, &["--json"]);
        assert_refused(&repo, &run, &command, "timeout of 1 s");
        assert!(
            took < Duration::from_secs(1) + MARGIN,
            "took {took:?}: {run:?}"
        );
    }
}

/// Whether the process runs: `ps` knows it and it is not a zombie, which has ended and only
/// waits for its parent to read its status.
#[cfg(unix)]
fn is_running(pid: &str) -> bool {
    let output = Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&output.stdout);
    let stat = stat.trim();
    !stat.is_empty() && !stat.starts_with('Z')
}

#[cfg(unix)]
#[test]
fn a_provider_whose_child_holds_its_output_open_is_stopped_with_its_child() {
    for provider in PROVIDERS {
        let repo = Repo::new("linger", "clean", provider);
        repo.misbehave("linger");
        repo.set_limits("timeout_seconds = 1");
        let command = format!("`standin_{provider} --check --misbehave=linger`");
        let (run, took) = timed_lint(&repo, &["--json"]);
        assert_refused(&repo, &run, &command, "timeout of 1 s");
        assert!(run.stderr.contains("kept its output open"), "{run:?}");
        assert!(
            took < Duration::from_secs(1) + MARGIN,
            "took {took:?}: {run:?}"
        );
        // The stand-in's child wrote its process id before the stand-in printed anything.
        let pid = fs::read_to_string(repo.root.join(".linger.pid")).unwrap();
        let pid = pid.trim();
        let deadline = Instant::now() + Duration::from_secs(2);
        while is_running(pid) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !is_running(pid),
            "the child {pid} still runs after lint returned"
        );
    }
}

/// Waits a little for `pid` to stop running: the stop and the reaping take a moment.
#[cfg(unix)]
fn ends_soon(pid: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    while is_running(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    !is_running(pid)
}

#[cfg(unix)]
#[test]
fn a_provider_that_leaves_its_process_group_is_stopped_all_the_same() {
    // The stand-in leaves a child in its own group, so that stopping the group succeeds, then
    // moves itself into lint's group: only a stop aimed at the provider itself reaches it.
    for provider in PROVIDERS {
        let repo = Repo::new("escape", "clean", provider);
        repo.misbehave("escape");
        repo.set_limits("timeout_seconds = 1");
        let command = format!("`standin_{provider} --check --misbehave=escape`");
        let started = Instant::now();
        let run = repo.lint_within(&["--json"], Duration::from_secs(1) + MARGIN);
        let took = started.elapsed();
        let escaped = fs::read_to_string(repo.root.join(".escape.pid")).unwrap();
        let escaped = escaped.trim();
        let Some(run) = run else {
            // Lint was killed, not the provider, which would outlive the test.
            Command::new("kill").args(["-9", escaped]).status().unwrap();
            panic!("lint did not return within the timeout plus the margin ({took:?})");
        };
        assert_refused(&repo, &run, &command, "timeout of 1 s");
        assert!(
            took < Duration::from_secs(1) + MARGIN,
            "took {took:?}: {run:?}"
        );
        assert!(
            ends_soon(escaped),
            "the provider {escaped} still runs after lint returned"
        );
        let child = fs::read_to_string(repo.root.join(".linger.pid")).unwrap();
        let child = child.trim();
        assert!(
            ends_soon(child),
            "the child {child} still runs after lint returned"
        );
    }
}

/// Decision CB-68: on Linux a run stops what it started even when it left the process group,
/// here by a session of its own. The group stop cannot reach it; only what became the child of
/// Codebase when the provider ended can.
#[cfg(target_os = "linux")]
#[test]
fn a_child_that_left_the_group_with_setsid_is_stopped_with_the_run() {
    for provider in PROVIDERS {
        let repo = Repo::new("setsid", "clean", provider);
        repo.misbehave("setsid");
        repo.set_limits("timeout_seconds = 1");
        let command = format!("`standin_{provider} --check --misbehave=setsid`");
        let (run, took) = timed_lint(&repo, &["--json"]);
        assert_refused(&repo, &run, &command, "timeout of 1 s");
        assert!(
            took < Duration::from_secs(1) + MARGIN,
            "took {took:?}: {run:?}"
        );
        let pid = fs::read_to_string(repo.root.join(".linger.pid")).unwrap();
        let pid = pid.trim();
        if !ends_soon(pid) {
            // Not left behind for the machine: the test has found what it looks for.
            Command::new("kill").args(["-9", pid]).status().unwrap();
            panic!("the child {pid} still runs after lint returned");
        }
    }
}

#[test]
fn a_provider_that_prints_much_on_stderr_is_read_to_the_end() {
    // Past what a run keeps of stderr, the rest must still be read: a pipe closed under the
    // provider would make it fail on its next write.
    for provider in PROVIDERS {
        let quiet = Repo::new("chatter-baseline", "warnings", provider);
        let checked = quiet.lint(&["--json"]);
        let repo = Repo::new("chatter", "warnings", provider);
        repo.misbehave("chatter");
        let run = repo.lint(&["--json"]);
        assert_eq!(run.code, checked.code, "{run:?}");
        assert_eq!(
            json_shape(&run, &repo.provider_name()),
            json_shape(&checked, &quiet.provider_name()),
        );
    }
}

#[test]
fn an_invalid_limit_is_refused_with_its_line() {
    let repo = Repo::new("bad-limit", "clean", "json");
    repo.set_limits("output_mib = 0");
    let run = repo.lint(&["--json"]);
    assert_eq!(run.code, Some(2), "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("config.toml:5: "), "{run:?}");
    assert!(run.stderr.contains("`limits.output_mib`"), "{run:?}");
}

/// What a run gives for the ignored-file tests: the rules found and what was skipped, as
/// (path, reason).
fn rules_and_skipped(run: &Run) -> (Vec<String>, Vec<(String, String)>) {
    let document: serde_json::Value = serde_json::from_str(&run.stdout)
        .unwrap_or_else(|error| panic!("not JSON ({error}): {}", run.stdout));
    let strings = |key: &str, field: &str| -> Vec<String> {
        document[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry[field].as_str().unwrap().to_owned())
            .collect()
    };
    let skipped = strings("skipped", "path")
        .into_iter()
        .zip(strings("skipped", "reason"))
        .collect();
    (strings("diagnostics", "rule"), skipped)
}

/// `.codebase/ignore.toml` on a provider named alone with no file list (the unrouted form,
/// whose result is filtered by the selection): what the lint section or `all` leaves out is
/// dropped from the result and reported, and the format section changes nothing.
#[test]
fn a_file_left_out_by_ignore_toml_is_dropped_from_an_unrouted_run_and_reported() {
    for provider in PROVIDERS {
        let ignored = |test: &str, section: &str, path: &str| {
            let repo = Repo::new(test, "findings", provider);
            fs::write(
                repo.root.join(".codebase/ignore.toml"),
                format!("[{section}]\npaths = [\"{path}\"]\n"),
            )
            .unwrap();
            let run = repo.lint(&["--json"]);
            (run.code, rules_and_skipped(&run))
        };
        let both = vec!["no-todo".to_owned(), "no-fixme".to_owned()];
        let none: Vec<(String, String)> = Vec::new();
        let left = |path: &str| vec![(path.to_owned(), "ignored".to_owned())];

        assert_eq!(
            ignored("ignore-lint", "lint", "src/app.txt"),
            (Some(0), (vec!["no-todo".to_owned()], left("src/app.txt"))),
            "{provider}: the error is in the file left out, the warning stays"
        );
        assert_eq!(
            ignored("ignore-all", "all", "README.txt"),
            (Some(1), (vec!["no-fixme".to_owned()], left("README.txt"))),
            "{provider}"
        );
        assert_eq!(
            ignored("ignore-format", "format", "src/app.txt"),
            (Some(1), (both, none)),
            "{provider}: the format section does not touch lint"
        );
    }
}
