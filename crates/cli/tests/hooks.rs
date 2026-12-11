//! The hooks of `codebase lint` end to end (decision CB-41): the binary, a fixture repository
//! that is a real git repository (the selection is the files git lists), a stand-in provider and
//! a stand-in hook (`examples/standin_hook.rs`), copied to `.codebase/hooks/lint.before` and
//! `lint.after`. What the stand-in does is set by environment variables, since a hook takes no
//! argument.

// The helpers are test code too: the lints that allow unwrap in tests see them through this.
#![cfg(test)]

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// What a run may take past its timeout, for the tests of the limits.
const MARGIN: Duration = Duration::from_secs(5);

fn examples() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let folder = exe
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("examples");
    let probe = folder.join(format!("standin_hook{}", std::env::consts::EXE_SUFFIX));
    assert!(
        probe.is_file(),
        "{} is missing: the stand-ins are examples, built by `cargo test` \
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

/// The hook's file name for a phase, as the platform has it.
fn hook_name(phase: &str) -> String {
    format!("lint.{phase}{}", std::env::consts::EXE_SUFFIX)
}

/// The path the errors name for the hook of a phase.
fn hook_file(phase: &str) -> String {
    Path::new(".codebase")
        .join("hooks")
        .join(hook_name(phase))
        .display()
        .to_string()
}

struct Repo {
    root: PathBuf,
    /// Where the stand-in hook records what it received, outside the repository.
    record: PathBuf,
    settings: Vec<(String, String)>,
}

impl Repo {
    fn new(test: &str, fixture: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("hooks");
        let root = base.join(format!("{test}-{fixture}"));
        let record = base.join(format!("{test}-{fixture}-record"));
        for folder in [&root, &record] {
            if folder.exists() {
                fs::remove_dir_all(folder).unwrap();
            }
        }
        fs::create_dir_all(&record).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lint");
        copy_tree(&fixtures.join(fixture), &root);
        copy_tree(&fixtures.join("adapters/json"), &root.join(".codebase"));
        git(&root, &["init", "-q"]);
        Self {
            root,
            record,
            settings: Vec::new(),
        }
    }

    /// Installs the stand-in as the hook of `phase`, doing `what`.
    fn hook(&mut self, phase: &str, what: &str) {
        let folder = self.root.join(".codebase/hooks");
        fs::create_dir_all(&folder).unwrap();
        let standin = examples().join(format!("standin_hook{}", std::env::consts::EXE_SUFFIX));
        fs::copy(standin, folder.join(hook_name(phase))).unwrap();
        self.settings.push((
            format!("STANDIN_HOOK_{}", phase.to_uppercase()),
            what.to_owned(),
        ));
    }

    fn set_limits(&self, limits: &str) {
        let path = self.root.join(".codebase/config.toml");
        let mut text = fs::read_to_string(&path).unwrap();
        text.push_str("\n[limits]\n");
        text.push_str(limits);
        text.push('\n');
        fs::write(&path, text).unwrap();
    }

    fn command(&self) -> Command {
        let mut all = vec![examples()];
        if let Some(rest) = std::env::var_os("PATH") {
            all.extend(std::env::split_paths(&rest));
        }
        let path: OsString = std::env::join_paths(all).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_codebase"));
        command
            .args(["lint", "--json"])
            .current_dir(&self.root)
            .env("PATH", path)
            .env("NO_COLOR", "1")
            .env("STANDIN_HOOK_DIR", &self.record);
        for (name, value) in &self.settings {
            command.env(name, value);
        }
        command
    }

    fn lint(&self) -> Run {
        Run::from(self.command().output().unwrap())
    }

    /// What the stand-in hook of `phase` received.
    fn received(&self, phase: &str) -> serde_json::Value {
        let text = fs::read_to_string(self.record.join(format!("{phase}.json"))).unwrap();
        serde_json::from_str(&text).unwrap()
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
    /// The JSON document, its duration, a measure, set to 0.
    fn document(&self) -> serde_json::Value {
        let mut document: serde_json::Value = serde_json::from_str(&self.stdout)
            .unwrap_or_else(|error| panic!("not JSON ({error}): {self:?}"));
        document["summary"]["duration_ms"] = serde_json::Value::from(0);
        document
    }

    fn assert_no_result(&self, file: &str) {
        assert_eq!(self.code, Some(2), "{self:?}");
        assert!(self.stdout.is_empty(), "{self:?}");
        assert!(self.stderr.contains(file), "{file} not in {self:?}");
    }
}

fn paths(document: &serde_json::Value) -> Vec<String> {
    document["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| diagnostic["location"]["path"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn hooks_that_change_nothing_leave_the_result_as_it_is() {
    let bare = Repo::new("identity-bare", "findings").lint();
    assert_eq!(bare.code, Some(1), "{bare:?}");
    let mut repo = Repo::new("identity", "findings");
    repo.hook("before", "pass");
    repo.hook("after", "pass");
    let run = repo.lint();
    assert_eq!(run.code, bare.code, "{run:?}");
    assert_eq!(run.document(), bare.document());
}

/// A repository where the provider reports a finding on a file git ignores, as a build output.
fn with_an_ignored_file(test: &str) -> Repo {
    let repo = Repo::new(test, "findings");
    fs::write(repo.root.join(".gitignore"), "build.txt\n").unwrap();
    fs::write(repo.root.join("build.txt"), "// FIXME generated\n").unwrap();
    repo
}

#[test]
fn a_finding_on_a_file_git_ignores_never_reaches_the_result_with_or_without_a_hook() {
    let bare = with_an_ignored_file("ignored-bare").lint();
    assert_eq!(bare.code, Some(1), "{bare:?}");
    assert!(
        !paths(&bare.document()).contains(&"build.txt".to_owned()),
        "{bare:?}"
    );
    // Adding a hook that changes nothing does not change which findings are kept.
    let mut repo = with_an_ignored_file("ignored-hooked");
    repo.hook("before", "pass");
    repo.hook("after", "pass");
    let hooked = repo.lint();
    assert_eq!(hooked.code, bare.code, "{hooked:?}");
    assert_eq!(hooked.document(), bare.document());
}

#[test]
fn an_after_hook_that_downgrades_a_rule_makes_lint_pass() {
    let bare = Repo::new("downgrade-bare", "findings").lint().document();
    assert_eq!(bare["summary"]["errors"], 1);
    let mut repo = Repo::new("downgrade", "findings");
    repo.hook("after", "downgrade:no-fixme");
    let run = repo.lint();
    assert_eq!(run.code, Some(0), "{run:?}");
    let document = run.document();
    assert_eq!(document["ok"], true);
    assert_eq!(document["exit"], 0);
    assert_eq!(document["summary"]["errors"], 0);
    assert_eq!(
        document["summary"]["warnings"],
        bare["summary"]["warnings"].as_u64().unwrap() + 1
    );
    assert!(
        document["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|diagnostic| diagnostic["severity"] == "warning")
    );
}

#[test]
fn an_after_hook_cannot_set_ok_the_summary_or_the_exit_code() {
    let bare = Repo::new("claim-bare", "findings").lint();
    let mut repo = Repo::new("claim", "findings");
    repo.hook("after", "claim-ok");
    let run = repo.lint();
    assert_eq!(run.code, Some(1), "{run:?}");
    assert_eq!(run.document(), bare.document());
}

#[test]
fn an_after_hook_receives_the_result_as_json_prints_it() {
    let mut repo = Repo::new("after-input", "findings");
    repo.hook("after", "pass");
    let run = repo.lint();
    assert_eq!(run.code, Some(1), "{run:?}");
    let received = repo.received("after");
    assert_eq!(received["schema"], "codebase.diagnostics/v1");
    assert_eq!(received["summary"]["errors"], 1);
}

#[test]
fn a_before_hook_that_narrows_the_files_removes_the_findings_of_the_others() {
    let mut repo = Repo::new("narrow", "findings");
    repo.hook("before", "subset:src/");
    let run = repo.lint();
    // The provider checked README.txt too: its warning must not reach the result.
    assert_eq!(run.code, Some(1), "{run:?}");
    let document = run.document();
    assert_eq!(paths(&document), ["src/app.txt"]);
    assert_eq!(document["summary"]["warnings"], 0);
    assert_eq!(document["summary"]["files_with_findings"], 1);
}

#[test]
fn a_before_hook_that_leaves_out_the_errors_makes_lint_pass() {
    let mut repo = Repo::new("narrow-pass", "findings");
    repo.hook("before", "subset:README");
    let run = repo.lint();
    assert_eq!(run.code, Some(0), "{run:?}");
    assert_eq!(paths(&run.document()), ["README.txt"]);
}

#[test]
fn a_before_hook_receives_the_selection_relative_to_the_root() {
    let mut repo = Repo::new("before-input", "findings");
    repo.hook("before", "pass");
    let run = repo.lint();
    assert_eq!(run.code, Some(1), "{run:?}");
    let received = repo.received("before");
    assert_eq!(received["schema"], "codebase.hook/v1");
    assert_eq!(received["hook"], "before");
    assert_eq!(received["intention"], "lint");
    let files: Vec<&str> = received["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file.as_str().unwrap())
        .collect();
    assert!(files.contains(&"src/app.txt"), "{files:?}");
    assert!(files.contains(&"README.txt"), "{files:?}");
    assert!(files.iter().all(|file| !file.starts_with('/')), "{files:?}");
}

#[test]
fn findings_an_after_hook_adds_outside_the_selection_do_not_reach_the_result() {
    let bare = Repo::new("outside-bare", "findings").lint();
    let mut repo = Repo::new("outside", "findings");
    repo.hook("after", "add:elsewhere/not-listed.txt");
    let run = repo.lint();
    assert_eq!(run.code, bare.code, "{run:?}");
    assert_eq!(run.document(), bare.document());
}

#[test]
fn a_hook_that_gives_no_valid_answer_ends_lint_with_exit_2_naming_its_file() {
    let cases = [
        ("before", "garbage"),
        ("before", "empty"),
        ("before", "array"),
        ("before", "array-of-files"),
        ("after", "array"),
        ("before", "foreign"),
        ("before", "fail"),
        ("after", "garbage"),
        ("after", "empty"),
        ("after", "fail"),
        ("after", "path:/etc/passwd"),
        ("after", "path:../outside.txt"),
        ("after", "path:C:/outside.txt"),
    ];
    for (phase, what) in cases {
        let mut repo = Repo::new(
            &format!("refused-{phase}-{}", what.replace(['/', ':'], "_")),
            "findings",
        );
        repo.hook(phase, what);
        let run = repo.lint();
        run.assert_no_result(&hook_file(phase));
    }
}

#[test]
fn a_hook_that_blocks_says_what_it_printed_on_stderr_without_its_control_characters() {
    let mut repo = Repo::new("blocks", "findings");
    repo.hook("before", "fail");
    let run = repo.lint();
    run.assert_no_result(&hook_file("before"));
    assert!(run.stderr.contains("exit"), "{run:?}");
    assert!(run.stderr.contains("the hook refuses this run"), "{run:?}");
    assert!(run.stderr.contains("second line"), "{run:?}");
    assert!(!run.stderr.contains('\u{1b}'), "{run:?}");
}

#[cfg(unix)]
#[test]
fn a_hook_that_cannot_be_started_ends_lint_with_exit_2_naming_its_file() {
    use std::os::unix::fs::PermissionsExt;
    let mut repo = Repo::new("not-executable", "findings");
    repo.hook("before", "pass");
    let file = repo.root.join(".codebase/hooks/lint.before");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    let run = repo.lint();
    run.assert_no_result(&hook_file("before"));
}

#[test]
fn a_hook_that_prints_past_the_output_limit_gives_no_result() {
    let mut repo = Repo::new("flood", "findings");
    repo.hook("after", "flood");
    repo.set_limits("output_mib = 1");
    let run = repo.lint();
    run.assert_no_result(&hook_file("after"));
    assert!(run.stderr.contains("output limit of 1 MiB"), "{run:?}");
}

#[test]
fn a_hook_that_prints_much_on_stderr_is_read_to_the_end() {
    let mut repo = Repo::new("chatter", "findings");
    repo.hook("before", "chatter");
    let run = repo.lint();
    assert_eq!(run.code, Some(1), "{run:?}");
}

#[test]
fn a_hook_that_never_ends_is_stopped_at_the_timeout() {
    let mut repo = Repo::new("hang", "findings");
    repo.hook("before", "hang");
    repo.set_limits("timeout_seconds = 1");
    let started = Instant::now();
    let run = repo.lint();
    run.assert_no_result(&hook_file("before"));
    assert!(run.stderr.contains("timeout of 1 s"), "{run:?}");
    assert!(started.elapsed() < Duration::from_secs(1) + MARGIN);
}

/// Whether `pid` still runs. A process that exited and waits to be reaped is not running.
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
fn a_hook_whose_child_holds_its_output_open_is_stopped_with_its_child() {
    for phase in ["before", "after"] {
        let mut repo = Repo::new(&format!("linger-{phase}"), "findings");
        repo.hook(phase, "linger");
        repo.set_limits("timeout_seconds = 1");
        let mut child = repo
            .command()
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let started = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if started.elapsed() > Duration::from_secs(1) + MARGIN {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("lint did not return within the timeout plus the margin");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let run = Run::from(child.wait_with_output().unwrap());
        run.assert_no_result(&hook_file(phase));
        assert!(run.stderr.contains("kept its output open"), "{run:?}");
        let pid = fs::read_to_string(repo.record.join("linger.pid")).unwrap();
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

/// Decision CB-68: the same holds for a hook, whose child moved to a session of its own.
#[cfg(target_os = "linux")]
#[test]
fn a_hook_child_that_left_the_group_with_setsid_is_stopped_with_the_run() {
    let mut repo = Repo::new("setsid-before", "findings");
    repo.hook("before", "setsid");
    repo.set_limits("timeout_seconds = 1");
    let run = repo.lint();
    run.assert_no_result(&hook_file("before"));
    let pid = fs::read_to_string(repo.record.join("linger.pid")).unwrap();
    let pid = pid.trim();
    let deadline = Instant::now() + Duration::from_secs(2);
    while is_running(pid) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    if is_running(pid) {
        Command::new("kill").args(["-9", pid]).status().unwrap();
        panic!("the child {pid} still runs after lint returned");
    }
}

#[test]
fn a_hook_path_that_is_not_a_file_gives_no_result_instead_of_no_hook() {
    let mut repo = Repo::new("hook-folder", "findings");
    repo.hook("before", "pass");
    let file = repo.root.join(".codebase/hooks").join(hook_name("before"));
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    let run = repo.lint();
    run.assert_no_result(&hook_file("before"));
    assert!(run.stderr.contains("not a file"), "{run:?}");
}

#[cfg(unix)]
#[test]
fn a_hook_that_is_a_dangling_link_gives_no_result_instead_of_no_hook() {
    let mut repo = Repo::new("hook-dangling", "findings");
    repo.hook("after", "pass");
    let file = repo.root.join(".codebase/hooks").join(hook_name("after"));
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink("nowhere", &file).unwrap();
    let run = repo.lint();
    run.assert_no_result(&hook_file("after"));
}

/// Makes the hook of `phase` a link to `target`; the file must not be there.
#[cfg(unix)]
fn link_hook(repo: &Repo, phase: &str, target: &Path) {
    let file = repo.root.join(".codebase/hooks").join(hook_name(phase));
    std::os::unix::fs::symlink(target, &file).unwrap();
}

#[cfg(unix)]
#[test]
fn a_hook_that_is_a_link_leaving_the_root_is_refused_and_not_run() {
    for phase in ["before", "after"] {
        let mut repo = Repo::new(&format!("hook-link-out-{phase}"), "findings");
        repo.hook(phase, "pass");
        let outside = repo.record.join("outside_hook");
        fs::copy(
            examples().join(format!("standin_hook{}", std::env::consts::EXE_SUFFIX)),
            &outside,
        )
        .unwrap();
        fs::remove_file(repo.root.join(".codebase/hooks").join(hook_name(phase))).unwrap();
        link_hook(&repo, phase, &outside);
        let run = repo.lint();
        run.assert_no_result(&hook_file(phase));
        assert!(run.stderr.contains("leaves the root"), "{run:?}");
        assert!(
            !repo.record.join(format!("{phase}.json")).exists(),
            "the hook ran"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_hook_that_is_a_link_staying_under_the_root_is_run() {
    let mut repo = Repo::new("hook-link-in", "findings");
    repo.hook("before", "pass");
    let inside = repo.root.join(".codebase/vendor_hook");
    fs::rename(
        repo.root.join(".codebase/hooks").join(hook_name("before")),
        &inside,
    )
    .unwrap();
    link_hook(&repo, "before", &inside);
    let run = repo.lint();
    assert_eq!(run.code, Some(1), "{run:?}");
    assert!(repo.record.join("before.json").exists(), "{run:?}");
}
