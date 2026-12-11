//! What Codebase's git hooks run at `git commit` (CB-90), end to end: the binary, a temporary
//! git repository with the dispatchers installed by `codebase githooks install`, real commits
//! that make git run the hooks, a stand-in for gitleaks (`examples/standin_gitleaks.rs`) and a
//! stand-in for commitlint (`examples/standin_commitlint.rs`, which replays what commitlint
//! 21.3.0 printed). No Node, no network.
//!
//! The riskiest invariant: a hook that cannot run its check refuses the commit; it never lets it
//! through in silence. Most of the tests below take away or break one thing the check needs (the
//! `codebase` binary, the scanner, commitlint, a clean exit of either) and look for the refusal,
//! and for the absence of a new commit.
//!
//! The planted value is built at run time, so that no source file holds it: the repository's own
//! secret scanner reads this file. Every run has a `PATH` of its own that holds only wrappers of
//! the few system tools the hooks need, the `codebase` of this build and, when a test wants
//! them, the stand-ins: a gitleaks or a commitlint of the machine is never found. Every git call
//! has an explicit identity and a fixed default branch, since a runner has no global one.

#![cfg(test)]
#![cfg(unix)]

#[path = "../examples/support/sha256.rs"]
mod sha256;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The value the scanner stand-in looks for, built here and nowhere written down.
fn planted() -> String {
    ["planted", "5b1d07e3", "9a42c6f8", "e1d0"].join("-")
}

fn executable(name: &str, folder: &str) -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let path = exe
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join(folder)
        .join(name);
    assert!(
        path.is_file(),
        "{} is missing: the stand-ins are examples, built by `cargo test` \
         (or `cargo build -p codebase-cli --examples`)",
        path.display()
    );
    path
}

/// A program of the system, found in the `PATH` of the test, as the dispatcher needs it.
fn system_tool(name: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap();
    std::env::split_paths(&path)
        .map(|folder| folder.join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("{name} is on the PATH of the tests"))
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/commit-msg")
}

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Run {
    fn new(output: &Output) -> Self {
        Self {
            // A hook killed by a signal has no code: -1 is a refusal like any other.
            code: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }
    }

    fn all(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// A repository with Codebase's hooks installed, and the folders a run needs beside it.
struct World {
    base: PathBuf,
    root: PathBuf,
    /// The first folder of the `PATH`: `codebase`, and the scanner stand-in.
    bin: PathBuf,
    /// The system tools the dispatcher uses, as wrappers.
    tools: PathBuf,
    /// Where the commitlint stand-in replays from.
    replay: PathBuf,
    tmp: PathBuf,
    value: String,
}

impl World {
    /// A repository with one commit, both hooks installed, the scanner stand-in on the `PATH`
    /// and the commitlint stand-in in the repository's `node_modules/.bin`, accepting every
    /// message unless a test says otherwise.
    fn new(test: &str) -> Self {
        let base = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("commit-hooks")
            .join(test);
        if base.exists() {
            fs::remove_dir_all(&base).unwrap();
        }
        let world = Self {
            root: base.join("repo"),
            bin: base.join("bin"),
            tools: base.join("tools"),
            replay: base.join("replay"),
            tmp: base.join("tmp"),
            value: planted(),
            base,
        };
        for folder in [
            &world.root,
            &world.bin,
            &world.tools,
            &world.replay,
            &world.tmp,
        ] {
            fs::create_dir_all(folder).unwrap();
        }
        symlink(env!("CARGO_BIN_EXE_codebase"), world.bin.join("codebase")).unwrap();
        fs::copy(
            executable(
                &format!("standin_gitleaks{}", std::env::consts::EXE_SUFFIX),
                "examples",
            ),
            world.bin.join("gitleaks"),
        )
        .unwrap();
        // A wrapper, not a link: git finds its own files from the path it runs as.
        for name in ["git", "head", "dirname", "cat"] {
            let wrapper = world.tools.join(name);
            fs::write(
                &wrapper,
                format!("#!/bin/sh\nexec '{}' \"$@\"\n", system_tool(name).display()),
            )
            .unwrap();
            fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let template = world.base.join("template");
        fs::create_dir_all(&template).unwrap();
        let init = world.git(&[
            "init",
            "-q",
            "-b",
            "main",
            &format!("--template={}", template.display()),
        ]);
        assert_eq!(init.code, 0, "{}", init.stderr);
        // The stand-in commitlint, where `codebase commit-msg` looks for the repository's own.
        let local = world.root.join("node_modules/.bin");
        fs::create_dir_all(&local).unwrap();
        fs::copy(
            executable(
                &format!("standin_commitlint{}", std::env::consts::EXE_SUFFIX),
                "examples",
            ),
            local.join("commitlint"),
        )
        .unwrap();
        world.replays("valid");
        let first = world.git(&["commit", "-q", "--allow-empty", "-m", "chore: first"]);
        assert_eq!(first.code, 0, "{}", first.stderr);
        let installed = world.codebase(&["githooks", "install"]);
        assert_eq!(installed.code, 0, "{}", installed.stderr);
        world
    }

    fn path(&self) -> std::ffi::OsString {
        std::env::join_paths([&self.bin, &self.tools]).unwrap()
    }

    /// A command in `folder`, with no `GIT_*` variable of the environment (a hook that runs the
    /// tests sets some), no git configuration of the user or the system, and the `PATH` above.
    fn command(&self, program: impl AsRef<std::ffi::OsStr>, folder: &Path) -> Command {
        let mut command = Command::new(program);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("PATH", self.path())
            .env("TMPDIR", &self.tmp)
            .env("NO_COLOR", "1")
            .env("STANDIN_SECRET", &self.value)
            .env("COMMITLINT_STANDIN", &self.replay);
        command
    }

    /// `git` in `folder`, with an explicit identity and no signing, and `env` added.
    fn git_with(&self, folder: &Path, args: &[&str], env: &[(&str, &str)]) -> Run {
        let git = system_tool("git");
        let mut command = self.command(git, folder);
        for (name, value) in env {
            command.env(name, value);
        }
        let output = command
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        Run::new(&output)
    }

    fn git_in(&self, folder: &Path, args: &[&str]) -> Run {
        self.git_with(folder, args, &[])
    }

    fn git(&self, args: &[&str]) -> Run {
        self.git_in(&self.root, args)
    }

    fn codebase(&self, args: &[&str]) -> Run {
        let output = self
            .command(env!("CARGO_BIN_EXE_codebase"), &self.root)
            .args(args)
            .output()
            .unwrap();
        Run::new(&output)
    }

    /// Makes the commitlint stand-in replay the recorded run `name`.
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
        fs::copy(
            fixtures().join("valid.json"),
            self.replay.join("stdout-repo-config"),
        )
        .unwrap();
    }

    /// Makes the stand-in refuse the message whose first line is `first_line` with the recorded
    /// run `refused`, and accept the others.
    fn refuses_message(&self, first_line: &str) {
        self.replays("valid");
        let slug: String = first_line
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        for (from, to) in [
            ("refused.json", format!("stdout-for-{slug}")),
            ("refused.exit", format!("exit-for-{slug}")),
        ] {
            fs::copy(fixtures().join(from), self.replay.join(to)).unwrap();
        }
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn leak_text(&self) -> String {
        format!("one\ntwo\ntoken = {}\nfour\n", self.value)
    }

    /// A file staged with the planted value on its third line.
    fn stage_leak(&self, path: &str) {
        self.write(path, &self.leak_text());
        assert_eq!(self.git(&["add", "--", path]).code, 0);
    }

    fn head(&self) -> String {
        let run = self.git(&["rev-parse", "HEAD"]);
        assert_eq!(run.code, 0, "{}", run.stderr);
        run.stdout.trim().to_owned()
    }

    fn commit(&self, message: &str) -> Run {
        self.git(&["commit", "-q", "-m", message])
    }

    /// No planted value and no hash of it in what a run printed, in any form it was given.
    fn assert_no_value(&self, run: &Run) {
        let everything = run.all();
        assert!(
            !everything.contains(&self.value),
            "the value is in the output: {everything}"
        );
        assert!(
            !everything.contains(&sha256::hex(self.value.as_bytes())),
            "the sha256 of the value is in the output: {everything}"
        );
    }

    /// A commit was refused: git failed, and HEAD did not move.
    fn assert_refused(&self, run: &Run, before: &str) {
        assert_ne!(run.code, 0, "the commit went through: {}", run.all());
        assert_eq!(self.head(), before, "a commit was made");
    }
}

#[test]
fn a_commit_with_a_staged_planted_value_is_refused_and_shows_neither_value_nor_hash() {
    let world = World::new("staged-leak");
    let before = world.head();
    world.stage_leak("src/config.txt");
    // The scanner prints the value unredacted: Codebase must not repeat it. (A scanner that also
    // prints on stderr gives no result at all, and the commit is refused: tests/secrets.rs.)
    let run = world.git_with(
        &world.root,
        &["commit", "-q", "-m", "feat: add parser"],
        &[("STANDIN_UNREDACTED", "1")],
    );
    world.assert_refused(&run, &before);
    world.assert_no_value(&run);
    let everything = run.all();
    assert!(everything.contains("standin-secret"), "{everything}");
    assert!(everything.contains("src/config.txt"), "{everything}");
    assert!(everything.contains(":3"), "{everything}");
}

#[test]
fn a_commit_with_a_malformed_message_is_refused_with_the_rule_named() {
    let world = World::new("bad-message");
    let before = world.head();
    world.refuses_message("Feat:add parser");
    world.write("src/a.txt", "clean\n");
    assert_eq!(world.git(&["add", "--", "src/a.txt"]).code, 0);
    let run = world.commit("Feat:add parser");
    world.assert_refused(&run, &before);
    let everything = run.all();
    assert!(everything.contains("type-case"), "{everything}");
    assert!(everything.contains("type-enum"), "{everything}");
}

#[test]
fn a_clean_commit_with_a_valid_message_succeeds() {
    let world = World::new("clean");
    let before = world.head();
    world.write("src/a.txt", "clean\n");
    assert_eq!(world.git(&["add", "--", "src/a.txt"]).code, 0);
    let run = world.commit("feat: add parser");
    assert_eq!(run.code, 0, "{}", run.all());
    assert_ne!(world.head(), before);
    assert_eq!(
        world.git(&["log", "-1", "--format=%s"]).stdout.trim(),
        "feat: add parser"
    );
}

#[test]
fn an_empty_commit_succeeds_without_running_the_scanner() {
    let world = World::new("empty");
    // Nothing is staged, so there is nothing to scan: the scanner is not needed, and its absence
    // refuses nothing.
    fs::remove_file(world.bin.join("gitleaks")).unwrap();
    let before = world.head();
    let run = world.git(&["commit", "-q", "--allow-empty", "-m", "chore: again"]);
    assert_eq!(run.code, 0, "{}", run.all());
    assert_ne!(world.head(), before);
}

// The riskiest invariant: a check that cannot run refuses the commit.

#[test]
fn a_commit_is_refused_when_codebase_is_not_on_the_path() {
    let world = World::new("no-codebase");
    let before = world.head();
    world.write("src/a.txt", "clean\n");
    assert_eq!(world.git(&["add", "--", "src/a.txt"]).code, 0);
    fs::remove_file(world.bin.join("codebase")).unwrap();
    let run = world.commit("feat: add parser");
    world.assert_refused(&run, &before);
    assert!(run.all().contains("codebase: not found"), "{}", run.all());
}

#[test]
fn a_commit_with_staged_files_is_refused_when_the_scanner_is_missing() {
    let world = World::new("no-scanner");
    let before = world.head();
    world.write("src/a.txt", "clean\n");
    assert_eq!(world.git(&["add", "--", "src/a.txt"]).code, 0);
    fs::remove_file(world.bin.join("gitleaks")).unwrap();
    let run = world.commit("feat: add parser");
    world.assert_refused(&run, &before);
    assert!(run.all().contains("gitleaks"), "{}", run.all());
}

#[test]
fn a_commit_is_refused_when_the_scanner_crashes_and_the_value_is_not_repeated() {
    let world = World::new("scanner-crash");
    let before = world.head();
    world.stage_leak("src/config.txt");
    let run = world.git_with(
        &world.root,
        &["commit", "-q", "-m", "feat: add parser"],
        &[("STANDIN_MODE", "fail")],
    );
    world.assert_refused(&run, &before);
    world.assert_no_value(&run);
}

#[test]
fn a_commit_is_refused_when_the_scanner_prints_what_cannot_be_read() {
    let world = World::new("scanner-garbage");
    let before = world.head();
    world.write("src/a.txt", "clean\n");
    assert_eq!(world.git(&["add", "--", "src/a.txt"]).code, 0);
    // A scanner that prints nothing a report can be read from, and exits 0.
    let bin = world.bin.join("gitleaks");
    fs::write(&bin, "#!/bin/sh\necho 'not a report'\nexit 0\n").unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    let run = world.commit("feat: add parser");
    world.assert_refused(&run, &before);
}

#[test]
fn a_commit_is_refused_when_commitlint_is_missing() {
    let world = World::new("no-commitlint");
    let before = world.head();
    fs::remove_file(world.root.join("node_modules/.bin/commitlint")).unwrap();
    world.write("src/a.txt", "clean\n");
    assert_eq!(world.git(&["add", "--", "src/a.txt"]).code, 0);
    let run = world.commit("feat: add parser");
    world.assert_refused(&run, &before);
    assert!(
        run.all().contains("no verdict on the commit message"),
        "{}",
        run.all()
    );
}

#[test]
fn a_commit_is_refused_when_commitlint_crashes_or_prints_what_cannot_be_read() {
    for (name, stdout, exit) in [
        ("crash", "", 3),
        ("garbage", "this is not a report", 0),
        ("empty", "", 0),
    ] {
        let world = World::new(&format!("commitlint-{name}"));
        let before = world.head();
        world.write("src/a.txt", "clean\n");
        assert_eq!(world.git(&["add", "--", "src/a.txt"]).code, 0);
        fs::write(world.replay.join("stdout"), stdout).unwrap();
        fs::write(world.replay.join("exit"), exit.to_string()).unwrap();
        let run = world.commit("feat: add parser");
        world.assert_refused(&run, &before);
        assert!(
            run.all().contains("no verdict on the commit message"),
            "{name}: {}",
            run.all()
        );
    }
}

#[test]
fn a_commit_is_refused_when_commitlint_does_not_end_within_the_timeout() {
    let world = World::new("commitlint-hang");
    let before = world.head();
    world.write(".codebase/config.toml", "[limits]\ntimeout_seconds = 1\n");
    world.write("src/a.txt", "clean\n");
    assert_eq!(
        world
            .git(&["add", "--", ".codebase/config.toml", "src/a.txt"])
            .code,
        0
    );
    fs::write(world.replay.join("mode"), "hang").unwrap();
    let started = std::time::Instant::now();
    let run = world.commit("feat: add parser");
    world.assert_refused(&run, &before);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(30),
        "the hook waited for a program that never ends"
    );
    assert!(run.all().contains("timeout"), "{}", run.all());
}

// What the hook is given by git when the commit is not a plain `git commit`.

#[test]
fn a_planted_value_in_a_file_committed_with_all_is_refused() {
    let world = World::new("commit-all");
    world.write("src/config.txt", "one\n");
    assert_eq!(world.git(&["add", "--", "src/config.txt"]).code, 0);
    assert_eq!(world.commit("feat: add config").code, 0);
    let before = world.head();
    // Modified, not staged: `commit -a` stages it in an index of its own, which git names to
    // the hook, and that index is the one to scan.
    world.write("src/config.txt", &world.leak_text());
    let run = world.git(&["commit", "-q", "-a", "-m", "feat: use config"]);
    world.assert_refused(&run, &before);
    world.assert_no_value(&run);
    assert!(run.all().contains("src/config.txt"), "{}", run.all());
}

#[test]
fn a_planted_value_in_a_file_committed_by_path_is_refused() {
    let world = World::new("commit-only");
    world.write("src/config.txt", "one\n");
    world.write("src/other.txt", "one\n");
    assert_eq!(world.git(&["add", "--", "src"]).code, 0);
    assert_eq!(world.commit("feat: add config").code, 0);
    let before = world.head();
    world.write("src/config.txt", &world.leak_text());
    let run = world.git(&[
        "commit",
        "-q",
        "-m",
        "feat: use config",
        "--",
        "src/config.txt",
    ]);
    world.assert_refused(&run, &before);
    world.assert_no_value(&run);
}

#[test]
fn a_planted_value_staged_beside_a_commit_by_path_is_not_taken_for_the_commit() {
    // The index that counts is the one the commit takes: a value staged in a file that
    // `commit -- other` leaves out is not in this commit.
    let world = World::new("commit-only-other");
    world.write("src/config.txt", "one\n");
    world.write("src/other.txt", "one\n");
    assert_eq!(world.git(&["add", "--", "src"]).code, 0);
    assert_eq!(world.commit("feat: add config").code, 0);
    world.stage_leak("src/config.txt");
    world.write("src/other.txt", "two\n");
    let run = world.git(&[
        "commit",
        "-q",
        "-m",
        "feat: edit other",
        "--",
        "src/other.txt",
    ]);
    assert_eq!(run.code, 0, "{}", run.all());
}

/// Once git knows the work tree, the scanner, which runs in the git directory, must still see the
/// staged files (CB-90, round 2).
#[test]
fn a_planted_value_is_refused_when_git_knows_the_work_tree() {
    let root_text = |world: &World| world.root.to_str().unwrap().to_owned();
    for (name, env) in [
        ("tree-absolute", vec![("GIT_WORK_TREE", "<root>")]),
        ("tree-relative", vec![("GIT_WORK_TREE", ".")]),
        (
            "dir-and-tree",
            vec![("GIT_DIR", ".git"), ("GIT_WORK_TREE", ".")],
        ),
        (
            "dir-and-absolute-tree",
            vec![("GIT_DIR", ".git"), ("GIT_WORK_TREE", "<root>")],
        ),
    ] {
        let world = World::new(&format!("work-tree-{name}"));
        let before = world.head();
        world.stage_leak("src/config.txt");
        let root = root_text(&world);
        let env: Vec<(&str, &str)> = env
            .into_iter()
            .map(|(key, value)| {
                (
                    key,
                    if value == "<root>" {
                        root.as_str()
                    } else {
                        value
                    },
                )
            })
            .collect();
        let run = world.git_with(
            &world.root,
            &["commit", "-q", "-m", "feat: add config"],
            &env,
        );
        world.assert_refused(&run, &before);
        world.assert_no_value(&run);
        assert!(
            run.all().contains("src/config.txt"),
            "{name}: {}",
            run.all()
        );
    }
}

#[test]
fn a_planted_value_is_refused_with_work_tree_given_to_git_as_an_option_or_in_its_configuration() {
    let world = World::new("work-tree-option");
    let before = world.head();
    world.stage_leak("src/config.txt");
    let tree = format!("--work-tree={}", world.root.display());
    let run = world.git(&[&tree, "commit", "-q", "-m", "feat: add config"]);
    world.assert_refused(&run, &before);
    world.assert_no_value(&run);

    let configured = World::new("work-tree-config");
    let before = configured.head();
    configured.stage_leak("src/config.txt");
    let set = configured.git(&["config", "core.worktree", configured.root.to_str().unwrap()]);
    assert_eq!(set.code, 0, "{}", set.stderr);
    let run = configured.commit("feat: add config");
    configured.assert_refused(&run, &before);
    configured.assert_no_value(&run);
    assert!(run.all().contains("src/config.txt"), "{}", run.all());
}

#[test]
fn the_first_commit_of_a_repository_is_checked_too() {
    let world = World::new("first-commit");
    // A repository with no commit: remove the one `new` made.
    assert_eq!(world.git(&["update-ref", "-d", "refs/heads/main"]).code, 0);
    world.stage_leak("src/config.txt");
    let run = world.commit("feat: add config");
    assert_ne!(run.code, 0, "{}", run.all());
    world.assert_no_value(&run);
    assert_eq!(world.git(&["rev-parse", "--verify", "-q", "HEAD"]).code, 1);
}

#[test]
fn an_amend_with_a_malformed_message_is_refused() {
    let world = World::new("amend");
    world.write("src/a.txt", "clean\n");
    assert_eq!(world.git(&["add", "--", "src/a.txt"]).code, 0);
    assert_eq!(world.commit("feat: add parser").code, 0);
    let before = world.head();
    world.refuses_message("Feat:add parser");
    let run = world.git(&["commit", "-q", "--amend", "-m", "Feat:add parser"]);
    world.assert_refused(&run, &before);
    assert!(run.all().contains("type-case"), "{}", run.all());
}

#[test]
fn a_planted_value_is_refused_in_a_linked_worktree_too() {
    let world = World::new("worktree");
    let linked = world.base.join("linked");
    let added = world.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "other",
        linked.to_str().unwrap(),
    ]);
    assert_eq!(added.code, 0, "{}", added.stderr);
    fs::write(linked.join("config.txt"), world.leak_text()).unwrap();
    assert_eq!(world.git_in(&linked, &["add", "--", "config.txt"]).code, 0);
    let before = world.git_in(&linked, &["rev-parse", "HEAD"]).stdout;
    let run = world.git_in(&linked, &["commit", "-q", "-m", "feat: add config"]);
    assert_ne!(run.code, 0, "{}", run.all());
    world.assert_no_value(&run);
    assert_eq!(world.git_in(&linked, &["rev-parse", "HEAD"]).stdout, before);
}

// The step itself, as a dispatcher calls it.

#[test]
fn the_step_of_the_commit_msg_hook_needs_the_message_file_and_the_pre_commit_one_needs_none() {
    let world = World::new("step");
    let pre = world.codebase(&["githooks", "run", "pre-commit"]);
    assert_eq!(pre.code, 0, "{}", pre.all());
    for args in [
        &["githooks", "run", "commit-msg"][..],
        &["githooks", "run", "commit-msg", ".git/NO_SUCH_MESSAGE"],
        &["githooks", "run", "commit-msg", "a", "b"],
    ] {
        let run = world.codebase(args);
        assert_eq!(run.code, 2, "{args:?}: {}", run.all());
        assert!(run.stdout.is_empty(), "{args:?}: {}", run.stdout);
    }
    let other = world.codebase(&["githooks", "run", "pre-push"]);
    assert_eq!(other.code, 2);
}

#[test]
fn a_refusal_says_that_the_commit_is_refused() {
    let world = World::new("says");
    world.stage_leak("src/config.txt");
    let run = world.commit("feat: add parser");
    assert!(run.all().contains("the commit is refused"), "{}", run.all());
}
