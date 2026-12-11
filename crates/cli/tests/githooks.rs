//! `codebase githooks install` and `uninstall` end to end (decision CB-178): the binary, real
//! git repositories in temporary folders, and real commits that make git run the hooks. The
//! hooks of this repository are never touched: every repository here is a temporary folder with
//! its own empty template, and every `GIT_*` variable of the environment is dropped, since a
//! hook that runs the tests sets `GIT_DIR`, which would point git at the clone.

#![cfg(test)]
#![cfg(unix)]

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A folder in the system's temporary directory, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "codebase-githooks-{}-{}-{nanos}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

/// A `PATH` that holds the `codebase` binary of this build, then the system's.
fn path_with_codebase() -> OsString {
    let binary = Path::new(env!("CARGO_BIN_EXE_codebase"));
    let mut paths = vec![binary.parent().unwrap().to_path_buf()];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    std::env::join_paths(paths).unwrap()
}

/// A command run in `dir` in a clean environment: no `GIT_*` variable, no user or system git
/// configuration.
fn clean(mut command: Command, dir: &Path) -> Command {
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .env("PATH", path_with_codebase());
    command
}

fn git_output(dir: &Path, args: &[&str]) -> Output {
    clean(Command::new("git"), dir).args(args).output().unwrap()
}

fn git(dir: &Path, args: &[&str]) {
    let output = git_output(dir, args);
    assert!(
        output.status.success(),
        "git {args:?} in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn codebase(dir: &Path, args: &[&str]) -> Output {
    clean(Command::new(env!("CARGO_BIN_EXE_codebase")), dir)
        .args(args)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A git repository with no hook, not even the samples, and one commit.
fn repo(root: &TempDir) -> PathBuf {
    let template = root.path().join("template");
    fs::create_dir(&template).unwrap();
    let work = root.path().join("work");
    fs::create_dir(&work).unwrap();
    git(
        &work,
        &["init", "-q", &format!("--template={}", template.display())],
    );
    git(
        &work,
        &["commit", "-q", "--allow-empty", "-m", "chore: first"],
    );
    work
}

/// Writes `bytes` at `path` with `mode`, creating the folder.
fn write_file(path: &Path, bytes: &[u8], mode: u32) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

/// A hook that appends `label` and its arguments to `marker`, then exits with `code`.
fn hook_text(marker: &Path, label: &str, code: i32) -> String {
    format!(
        "#!/bin/sh\necho \"{label} $*\" >> '{}'\nexit {code}\n",
        marker.display()
    )
}

/// A stand-in `codebase` that logs what it is asked and exits with `FAKE_EXIT` (0 by default),
/// in a folder that holds nothing else; the log is `FAKE_LOG`.
fn fake_codebase(root: &TempDir) -> PathBuf {
    let bin = root.path().join("fake-bin");
    write_file(
        &bin.join("codebase"),
        b"#!/bin/sh\necho \"codebase $*\" >> \"$FAKE_LOG\"\nexit \"${FAKE_EXIT:-0}\"\n",
        0o755,
    );
    bin
}

/// A commit in `dir`, with the fake `codebase` first on the `PATH`.
fn commit_with_fake(dir: &Path, fake_bin: &Path, log: &Path, exit: &str, message: &str) -> Output {
    let mut paths = vec![fake_bin.to_path_buf()];
    paths.extend(std::env::split_paths(&path_with_codebase()));
    clean(Command::new("git"), dir)
        .args(["commit", "-q", "--allow-empty", "-m", message])
        .env("PATH", std::env::join_paths(paths).unwrap())
        .env("FAKE_LOG", log)
        .env("FAKE_EXIT", exit)
        .output()
        .unwrap()
}

fn lines(path: &Path) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

#[test]
fn a_commit_runs_codebases_step_then_the_existing_hook() {
    let root = TempDir::new();
    let work = repo(&root);
    let marker = root.path().join("marker");
    let hooks = work.join(".git/hooks");
    write_file(
        &hooks.join("pre-commit"),
        hook_text(&marker, "existing", 0).as_bytes(),
        0o755,
    );
    write_file(
        &hooks.join("commit-msg"),
        hook_text(&marker, "existing-msg", 0).as_bytes(),
        0o755,
    );

    let installed = codebase(&work, &["githooks", "install"]);
    assert!(installed.status.success(), "{}", stderr(&installed));

    let fake = fake_codebase(&root);
    let log = root.path().join("log");
    let committed = commit_with_fake(&work, &fake, &log, "0", "chore: second");
    assert!(committed.status.success(), "{}", stderr(&committed));

    // Codebase's step first, for each hook, with the hook's arguments; then the existing hook.
    let log = lines(&log);
    assert_eq!(
        log.first().map(String::as_str),
        Some("codebase githooks run pre-commit")
    );
    assert!(
        log.get(1)
            .is_some_and(|line| line.starts_with("codebase githooks run commit-msg ")),
        "{log:?}"
    );
    let marker = lines(&marker);
    assert_eq!(
        marker.first().map(String::as_str),
        Some("existing "),
        "{marker:?}"
    );
    // The commit message file is passed on to the existing commit-msg hook.
    assert!(
        marker.get(1).is_some_and(
            |line| line.starts_with("existing-msg ") && line.contains("COMMIT_EDITMSG")
        ),
        "{marker:?}"
    );
}

#[test]
fn a_commit_runs_the_real_binary_and_is_refused_when_commitlint_cannot_be_found() {
    // The commit-msg step checks the message with commitlint, which this repository and the
    // `PATH` below do not have, whatever the machine has: no verdict, so no commit (CB-90).
    // The commits that go through with the stand-ins are in `commit_hooks.rs`.
    let root = TempDir::new();
    let work = repo(&root);
    let installed = codebase(&work, &["githooks", "install"]);
    assert!(installed.status.success(), "{}", stderr(&installed));
    // A `PATH` of wrappers: `codebase`, and the few system tools the dispatcher uses.
    let bin = root.path().join("bin");
    fs::create_dir(&bin).unwrap();
    symlink(env!("CARGO_BIN_EXE_codebase"), bin.join("codebase")).unwrap();
    for name in ["git", "head", "dirname", "cat"] {
        let real = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|folder| folder.join(name))
            .find(|candidate| candidate.is_file())
            .unwrap();
        write_file(
            &bin.join(name),
            format!("#!/bin/sh\nexec '{}' \"$@\"\n", real.display()).as_bytes(),
            0o755,
        );
    }
    let output = clean(Command::new("git"), &work)
        .env("PATH", &bin)
        .args(["commit", "-q", "--allow-empty", "-m", "chore: second"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("no verdict on the commit message"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_failing_existing_hook_still_refuses_the_commit_and_codebases_step_ran() {
    let root = TempDir::new();
    let work = repo(&root);
    let marker = root.path().join("marker");
    write_file(
        &work.join(".git/hooks/pre-commit"),
        hook_text(&marker, "existing", 1).as_bytes(),
        0o755,
    );
    assert!(codebase(&work, &["githooks", "install"]).status.success());

    let fake = fake_codebase(&root);
    let log = root.path().join("log");
    let committed = commit_with_fake(&work, &fake, &log, "0", "chore: second");
    assert!(!committed.status.success());
    assert_eq!(lines(&log), ["codebase githooks run pre-commit"]);
    assert_eq!(lines(&marker), ["existing "]);
}

#[test]
fn a_failing_codebase_step_refuses_the_commit_and_the_existing_hook_still_runs() {
    let root = TempDir::new();
    let work = repo(&root);
    let marker = root.path().join("marker");
    write_file(
        &work.join(".git/hooks/pre-commit"),
        hook_text(&marker, "existing", 0).as_bytes(),
        0o755,
    );
    assert!(codebase(&work, &["githooks", "install"]).status.success());

    let fake = fake_codebase(&root);
    let log = root.path().join("log");
    let committed = commit_with_fake(&work, &fake, &log, "3", "chore: second");
    assert!(!committed.status.success());
    assert_eq!(
        lines(&marker),
        ["existing "],
        "the existing hook is never left unrun"
    );
}

#[test]
fn a_commit_is_refused_when_codebase_is_not_on_the_path() {
    let root = TempDir::new();
    let work = repo(&root);
    let marker = root.path().join("marker");
    write_file(
        &work.join(".git/hooks/pre-commit"),
        hook_text(&marker, "existing", 0).as_bytes(),
        0o755,
    );
    assert!(codebase(&work, &["githooks", "install"]).status.success());

    let output = clean(Command::new("git"), &work)
        .args(["commit", "-q", "--allow-empty", "-m", "chore: second"])
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("not found on PATH"),
        "{}",
        stderr(&output)
    );
    assert_eq!(lines(&marker), ["existing "]);
}

#[test]
fn installing_twice_leaves_one_dispatcher_and_the_hook_chained_once() {
    let root = TempDir::new();
    let work = repo(&root);
    let marker = root.path().join("marker");
    let hooks = work.join(".git/hooks");
    let original = hook_text(&marker, "existing", 0);
    write_file(&hooks.join("pre-commit"), original.as_bytes(), 0o755);

    assert!(codebase(&work, &["githooks", "install"]).status.success());
    let first = names(&hooks);
    let dispatcher = fs::read(hooks.join("pre-commit")).unwrap();
    let second = codebase(&work, &["githooks", "install"]);
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(stdout(&second).contains("unchanged"), "{}", stdout(&second));

    assert_eq!(names(&hooks), first);
    assert_eq!(
        first,
        ["commit-msg", "pre-commit", "pre-commit.codebase-chained"]
    );
    assert_eq!(fs::read(hooks.join("pre-commit")).unwrap(), dispatcher);
    assert_eq!(
        fs::read_to_string(hooks.join("pre-commit.codebase-chained")).unwrap(),
        original
    );

    let fake = fake_codebase(&root);
    let log = root.path().join("log");
    let committed = commit_with_fake(&work, &fake, &log, "0", "chore: second");
    assert!(committed.status.success());
    assert_eq!(
        lines(&marker),
        ["existing "],
        "chained once: it runs once per commit"
    );
}

#[test]
fn a_hooks_path_in_the_repository_is_where_the_dispatcher_is_written() {
    let root = TempDir::new();
    let work = repo(&root);
    git(&work, &["config", "core.hooksPath", "tools/hooks"]);
    let marker = root.path().join("marker");
    write_file(
        &work.join("tools/hooks/pre-commit"),
        hook_text(&marker, "existing", 0).as_bytes(),
        0o755,
    );

    // From a subfolder: the relative path starts at the top of the working tree.
    let sub = work.join("sub");
    fs::create_dir(&sub).unwrap();
    let installed = codebase(&sub, &["githooks", "install"]);
    assert!(installed.status.success(), "{}", stderr(&installed));

    assert!(
        work.join("tools/hooks/pre-commit.codebase-chained")
            .is_file()
    );
    assert!(work.join("tools/hooks/commit-msg").is_file());
    assert!(!work.join(".git/hooks").join("pre-commit").exists());
    assert!(!sub.join("tools").exists());

    let fake = fake_codebase(&root);
    let log = root.path().join("log");
    assert!(
        commit_with_fake(&work, &fake, &log, "0", "chore: second")
            .status
            .success()
    );
    assert_eq!(lines(&marker), ["existing "]);
    assert_eq!(lines(&log).len(), 2);
}

#[test]
fn an_absolute_hooks_path_outside_the_repository_is_used() {
    let root = TempDir::new();
    let work = repo(&root);
    let shared = root.path().join("shared-hooks");
    git(
        &work,
        &["config", "core.hooksPath", shared.to_str().unwrap()],
    );

    let installed = codebase(&work, &["githooks", "install"]);
    assert!(installed.status.success(), "{}", stderr(&installed));
    assert_eq!(names(&shared), ["commit-msg", "pre-commit"]);
    assert!(!work.join(".git/hooks").exists());
}

#[test]
fn a_linked_worktree_gets_the_dispatcher_in_the_common_hooks_folder() {
    let root = TempDir::new();
    let work = repo(&root);
    let linked = root.path().join("linked");
    git(
        &work,
        &[
            "worktree",
            "add",
            "-q",
            linked.to_str().unwrap(),
            "-b",
            "feature",
        ],
    );
    let marker = root.path().join("marker");
    write_file(
        &work.join(".git/hooks/pre-commit"),
        hook_text(&marker, "existing", 0).as_bytes(),
        0o755,
    );

    let installed = codebase(&linked, &["githooks", "install"]);
    assert!(installed.status.success(), "{}", stderr(&installed));

    assert!(
        work.join(".git/hooks/pre-commit.codebase-chained")
            .is_file()
    );
    assert!(work.join(".git/hooks/commit-msg").is_file());
    assert!(
        !work
            .join(".git/worktrees")
            .join("linked")
            .join("hooks")
            .exists()
    );

    // A commit in the linked worktree runs both, and so does one in the main working tree.
    let fake = fake_codebase(&root);
    let log = root.path().join("log");
    assert!(
        commit_with_fake(&linked, &fake, &log, "0", "chore: in linked")
            .status
            .success()
    );
    assert!(
        commit_with_fake(&work, &fake, &log, "0", "chore: in main")
            .status
            .success()
    );
    assert_eq!(lines(&marker), ["existing ", "existing "]);
}

#[test]
fn a_relative_hooks_path_in_a_linked_worktree_starts_at_that_worktree() {
    let root = TempDir::new();
    let work = repo(&root);
    git(&work, &["config", "core.hooksPath", "hooks-here"]);
    let linked = root.path().join("linked");
    git(
        &work,
        &[
            "worktree",
            "add",
            "-q",
            linked.to_str().unwrap(),
            "-b",
            "feature",
        ],
    );

    let installed = codebase(&linked, &["githooks", "install"]);
    assert!(installed.status.success(), "{}", stderr(&installed));
    assert!(linked.join("hooks-here/pre-commit").is_file());
    assert!(!work.join("hooks-here").exists());
}

#[test]
fn uninstalling_restores_the_original_hook_byte_for_byte_with_its_mode() {
    let root = TempDir::new();
    let work = repo(&root);
    let hooks = work.join(".git/hooks");
    // Not UTF-8, and a mode that is neither the default nor the dispatcher's.
    let original: &[u8] = b"#!/bin/sh\n# \xe9 \xff\xfe\nexit 0\n";
    write_file(&hooks.join("pre-commit"), original, 0o750);

    assert!(codebase(&work, &["githooks", "install"]).status.success());
    assert_ne!(fs::read(hooks.join("pre-commit")).unwrap(), original);
    let uninstalled = codebase(&work, &["githooks", "uninstall"]);
    assert!(uninstalled.status.success(), "{}", stderr(&uninstalled));

    assert_eq!(fs::read(hooks.join("pre-commit")).unwrap(), original);
    assert_eq!(mode(&hooks.join("pre-commit")), 0o750);
    // What Codebase added is gone: the dispatcher of the hook that had none, the chained file.
    assert_eq!(names(&hooks), ["pre-commit"]);
}

#[test]
fn uninstalling_gives_back_a_hook_that_is_a_link() {
    let root = TempDir::new();
    let work = repo(&root);
    let hooks = work.join(".git/hooks");
    let script = root.path().join("shared-pre-commit");
    write_file(&script, b"#!/bin/sh\nexit 0\n", 0o755);
    fs::create_dir_all(&hooks).unwrap();
    symlink(&script, hooks.join("pre-commit")).unwrap();

    assert!(codebase(&work, &["githooks", "install"]).status.success());
    assert_eq!(
        fs::read(&script).unwrap(),
        b"#!/bin/sh\nexit 0\n",
        "never written through"
    );
    assert!(codebase(&work, &["githooks", "uninstall"]).status.success());

    assert_eq!(fs::read_link(hooks.join("pre-commit")).unwrap(), script);
    assert_eq!(fs::read(&script).unwrap(), b"#!/bin/sh\nexit 0\n");
}

#[test]
fn uninstalling_with_no_hook_before_leaves_the_folder_as_it_was() {
    let root = TempDir::new();
    let work = repo(&root);
    assert!(codebase(&work, &["githooks", "install"]).status.success());
    assert!(codebase(&work, &["githooks", "uninstall"]).status.success());
    assert!(names(&work.join(".git/hooks")).is_empty());
    // And again: nothing to do is not an error.
    let again = codebase(&work, &["githooks", "uninstall"]);
    assert!(again.status.success(), "{}", stderr(&again));
}

#[test]
fn a_hook_that_replaced_the_dispatcher_and_the_chained_one_are_both_kept() {
    let root = TempDir::new();
    let work = repo(&root);
    let hooks = work.join(".git/hooks");
    write_file(
        &hooks.join("pre-commit"),
        b"#!/bin/sh\necho original\n",
        0o755,
    );
    assert!(codebase(&work, &["githooks", "install"]).status.success());
    // Another tool writes its own hook over the dispatcher.
    write_file(
        &hooks.join("pre-commit"),
        b"#!/bin/sh\necho theirs\n",
        0o755,
    );

    let uninstalled = codebase(&work, &["githooks", "uninstall"]);
    assert!(uninstalled.status.success(), "{}", stderr(&uninstalled));
    assert_eq!(
        fs::read(hooks.join("pre-commit")).unwrap(),
        b"#!/bin/sh\necho theirs\n"
    );
    assert_eq!(
        fs::read(hooks.join("pre-commit.codebase-chained")).unwrap(),
        b"#!/bin/sh\necho original\n"
    );
    assert!(stdout(&uninstalled).contains("pre-commit.codebase-chained"));

    // Installing now would have to overwrite the chained hook: refused, nothing changes.
    let installed = codebase(&work, &["githooks", "install"]);
    assert_eq!(installed.status.code(), Some(2));
    assert!(
        stderr(&installed).contains("pre-commit.codebase-chained"),
        "{}",
        stderr(&installed)
    );
    assert_eq!(
        fs::read(hooks.join("pre-commit")).unwrap(),
        b"#!/bin/sh\necho theirs\n"
    );
    assert!(!hooks.join("commit-msg").exists(), "all or nothing");
}

#[test]
fn a_folder_in_place_of_a_hook_is_refused_and_nothing_is_written() {
    let root = TempDir::new();
    let work = repo(&root);
    let hooks = work.join(".git/hooks");
    fs::create_dir_all(hooks.join("commit-msg")).unwrap();

    let installed = codebase(&work, &["githooks", "install"]);
    assert_eq!(installed.status.code(), Some(2));
    assert!(
        stderr(&installed).contains("commit-msg"),
        "{}",
        stderr(&installed)
    );
    assert!(!hooks.join("pre-commit").exists());
}

#[test]
fn outside_a_repository_the_commands_fail_with_a_message() {
    let root = TempDir::new();
    for command in ["install", "uninstall"] {
        let output = codebase(root.path(), &["githooks", command]);
        assert_eq!(output.status.code(), Some(2), "{command}");
        assert!(
            stderr(&output).starts_with("codebase: "),
            "{}",
            stderr(&output)
        );
    }
}

#[test]
fn the_step_of_a_hook_runs_its_check_and_only_the_two_hooks_exist() {
    let root = TempDir::new();
    let work = repo(&root);
    // Nothing is staged, so there is nothing to scan and no scanner is needed.
    let run = codebase(&work, &["githooks", "run", "pre-commit"]);
    assert!(run.status.success(), "{}", stderr(&run));
    // A message file that does not exist gives no verdict, which is a refusal.
    let msg = codebase(
        &work,
        &["githooks", "run", "commit-msg", ".git/COMMIT_EDITMSG"],
    );
    assert_eq!(msg.status.code(), Some(2));
    let other = codebase(&work, &["githooks", "run", "pre-push"]);
    assert_eq!(other.status.code(), Some(2));
}

#[test]
fn a_missing_or_unknown_subcommand_is_a_usage_error() {
    let root = TempDir::new();
    let work = repo(&root);
    for args in [
        &["githooks"][..],
        &["githooks", "frobnicate"],
        &["githooks", "install", "extra"],
    ] {
        let output = codebase(&work, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(stderr(&output).contains("install"), "{}", stderr(&output));
    }
    assert!(names(&work.join(".git")).iter().all(|name| name != "hooks"));
}

/// A repository in a folder whose name holds a space.
fn repo_with_space(root: &TempDir) -> PathBuf {
    let template = root.path().join("template");
    fs::create_dir(&template).unwrap();
    let work = root.path().join("my work");
    fs::create_dir(&work).unwrap();
    git(
        &work,
        &["init", "-q", &format!("--template={}", template.display())],
    );
    git(
        &work,
        &["commit", "-q", "--allow-empty", "-m", "chore: first"],
    );
    work
}

/// The layout of husky 9: `core.hooksPath` is `.husky/_`, whose `pre-commit` hands over to `h`,
/// which finds the real hook, `.husky/pre-commit`, from the name it was started under and from
/// the folder above its own. Such a hook must run as it did before the install.
fn husky_layout(work: &Path, marker: &Path) {
    git(work, &["config", "core.hooksPath", ".husky/_"]);
    write_file(
        &work.join(".husky/_/pre-commit"),
        b"#!/usr/bin/env sh\n. \"$(dirname \"$0\")/h\"\n",
        0o755,
    );
    write_file(
        &work.join(".husky/_/h"),
        b"#!/usr/bin/env sh\nn=$(basename \"$0\")\ns=$(dirname \"$(dirname \"$0\")\")/$n\n\
[ ! -f \"$s\" ] && exit 0\nsh -e \"$s\" \"$@\"\nc=$?\nexit $c\n",
        0o755,
    );
    write_file(
        &work.join(".husky/pre-commit"),
        format!("echo HUSKY-RAN >> '{}'\nexit 1\n", marker.display()).as_bytes(),
        0o755,
    );
}

#[test]
fn a_hook_that_finds_its_work_from_its_own_name_and_place_still_runs_and_still_refuses() {
    let root = TempDir::new();
    let work = repo_with_space(&root);
    let marker = root.path().join("marker");
    husky_layout(&work, &marker);
    let before = git_output(&work, &["commit", "-q", "--allow-empty", "-m", "chore: x"]);
    assert!(
        !before.status.success(),
        "the husky hook refuses before the install"
    );
    assert_eq!(lines(&marker), ["HUSKY-RAN"]);

    let installed = codebase(&work, &["githooks", "install"]);
    assert!(installed.status.success(), "{}", stderr(&installed));
    let after = git_output(&work, &["commit", "-q", "--allow-empty", "-m", "chore: x"]);
    assert!(!after.status.success(), "{}", stderr(&after));
    assert_eq!(
        lines(&marker),
        ["HUSKY-RAN", "HUSKY-RAN"],
        "the hook ran again"
    );

    // And uninstalling gives the stub back as it was.
    assert!(codebase(&work, &["githooks", "uninstall"]).status.success());
    assert_eq!(
        fs::read(work.join(".husky/_/pre-commit")).unwrap(),
        b"#!/usr/bin/env sh\n. \"$(dirname \"$0\")/h\"\n"
    );
    assert_eq!(names(&work.join(".husky/_")), ["h", "pre-commit"]);
}

#[test]
fn a_chained_hook_sees_the_path_git_gave_it_not_the_chained_name() {
    let root = TempDir::new();
    let work = repo(&root);
    let marker = root.path().join("marker");
    let hooks = work.join(".git/hooks");
    write_file(
        &hooks.join("pre-commit"),
        format!("#!/bin/sh -e\necho \"$0\" >> '{}'\n", marker.display()).as_bytes(),
        0o755,
    );
    assert!(codebase(&work, &["githooks", "install"]).status.success());
    let fake = fake_codebase(&root);
    let log = root.path().join("log");
    assert!(
        commit_with_fake(&work, &fake, &log, "0", "chore: second")
            .status
            .success()
    );
    let seen = lines(&marker);
    assert!(
        seen.first()
            .is_some_and(|line| line.ends_with("hooks/pre-commit")),
        "{seen:?}"
    );
}

/// Installs over a `pre-commit` made of `text`, then returns what the install printed.
fn install_over(text: &str) -> (TempDir, PathBuf, String) {
    let root = TempDir::new();
    let work = repo(&root);
    write_file(&work.join(".git/hooks/pre-commit"), text.as_bytes(), 0o755);
    let installed = codebase(&work, &["githooks", "install"]);
    assert!(installed.status.success(), "{}", stderr(&installed));
    let said = stdout(&installed);
    (root, work, said)
}

#[test]
fn a_shell_hook_larger_than_128_kib_still_runs_and_its_status_is_kept() {
    // The script is one argument of `sh -c`: past 128 KiB the system refuses to start it. The
    // dispatcher runs a large hook as the file it is.
    let root = TempDir::new();
    let work = repo(&root);
    let marker = root.path().join("marker");
    let mut text = hook_text(&marker, "large", 3);
    text.push_str(&format!("# {}\n", "x".repeat(180 * 1024)));
    write_file(&work.join(".git/hooks/pre-commit"), text.as_bytes(), 0o755);
    assert!(codebase(&work, &["githooks", "install"]).status.success());
    let fake = fake_codebase(&root);
    let log = root.path().join("log");
    let committed = commit_with_fake(&work, &fake, &log, "0", "chore: second");
    assert_eq!(lines(&marker), ["large "], "{}", stderr(&committed));
    assert!(
        !committed.status.success(),
        "the status 3 of the hook is lost"
    );
}

#[test]
fn the_install_says_when_the_hook_it_chains_is_not_a_shell_script() {
    for text in [
        "#!/usr/bin/env python3\nprint('x')\n",
        "#!/usr/bin/env node\n",
        "echo no shebang\n",
    ] {
        let (_root, _work, said) = install_over(text);
        assert!(
            said.contains("pre-commit.codebase-chained is not a shell script"),
            "{said}"
        );
    }
    for text in ["#!/bin/sh\ntrue\n", "#!/usr/bin/env zsh\ntrue\n"] {
        let (_root, _work, said) = install_over(text);
        assert!(!said.contains("is not a shell script"), "{said}");
        assert!(!said.contains("bash script"), "{said}");
    }
}

#[test]
fn the_install_says_what_a_chained_bash_hook_loses() {
    let (_root, _work, said) = install_over("#!/usr/bin/env bash\ntrue\n");
    assert!(said.contains("is a bash script"), "{said}");
    assert!(said.contains("BASH_SOURCE"), "{said}");
}

#[test]
fn a_folder_in_the_place_of_the_chained_hook_refuses_the_install_and_names_it() {
    let root = TempDir::new();
    let work = repo(&root);
    fs::create_dir_all(work.join(".git/hooks/pre-commit.codebase-chained")).unwrap();
    let installed = codebase(&work, &["githooks", "install"]);
    assert_eq!(installed.status.code(), Some(2));
    assert!(
        stderr(&installed).contains("pre-commit.codebase-chained is not a file"),
        "{}",
        stderr(&installed)
    );
    assert!(!work.join(".git/hooks/pre-commit").exists());
}

#[test]
fn a_hooks_path_from_the_global_configuration_is_said_to_be_shared() {
    let root = TempDir::new();
    let work = repo(&root);
    let shared = root.path().join("shared-hooks");
    let global = root.path().join("gitconfig");
    fs::write(
        &global,
        format!("[core]\n\thooksPath = {}\n", shared.display()),
    )
    .unwrap();
    let installed = clean(Command::new(env!("CARGO_BIN_EXE_codebase")), &work)
        .args(["githooks", "install"])
        .env("GIT_CONFIG_GLOBAL", &global)
        .output()
        .unwrap();
    assert!(installed.status.success(), "{}", stderr(&installed));
    assert!(shared.join("pre-commit").is_file());
    assert!(
        stdout(&installed).contains("comes from the global git configuration"),
        "{}",
        stdout(&installed)
    );
    // A value set in the repository is its own: nothing is said.
    let local_root = TempDir::new();
    let local = repo(&local_root);
    git(&local, &["config", "core.hooksPath", "tools/hooks"]);
    let installed = codebase(&local, &["githooks", "install"]);
    assert!(
        !stdout(&installed).contains("git configuration"),
        "{}",
        stdout(&installed)
    );
}

#[test]
fn the_hook_is_never_missing_from_the_folder_while_the_install_chains_it() {
    // The old hook keeps its path until the dispatcher replaces it in one rename: after the
    // install both names hold what they should, and nothing else is left in the folder.
    let root = TempDir::new();
    let work = repo(&root);
    let hooks = work.join(".git/hooks");
    let marker = root.path().join("marker");
    let text = hook_text(&marker, "existing", 0);
    write_file(&hooks.join("pre-commit"), text.as_bytes(), 0o751);
    assert!(codebase(&work, &["githooks", "install"]).status.success());
    assert_eq!(
        fs::read_to_string(hooks.join("pre-commit.codebase-chained")).unwrap(),
        text
    );
    assert_eq!(mode(&hooks.join("pre-commit.codebase-chained")), 0o751);
    assert!(
        fs::read_to_string(hooks.join("pre-commit"))
            .unwrap()
            .contains("codebase githooks dispatcher")
    );
    assert_eq!(
        names(&hooks),
        ["commit-msg", "pre-commit", "pre-commit.codebase-chained"]
    );
    // Uninstalling gives the hook back, byte for byte.
    assert!(codebase(&work, &["githooks", "uninstall"]).status.success());
    assert_eq!(fs::read_to_string(hooks.join("pre-commit")).unwrap(), text);
    assert_eq!(mode(&hooks.join("pre-commit")), 0o751);
}

#[test]
fn a_git_variable_of_the_caller_does_not_move_the_repository_the_hooks_go_to() {
    // The git calls of the command clear the variables that point git at a repository
    // (pitfall P3): with `GIT_DIR` on another repository, the hooks of the current folder's
    // repository are the ones written.
    let root = TempDir::new();
    let work = repo(&root);
    let other = root.path().join("other");
    fs::create_dir(&other).unwrap();
    git(&other, &["init", "-q"]);
    let installed = clean(Command::new(env!("CARGO_BIN_EXE_codebase")), &work)
        .args(["githooks", "install"])
        .env("GIT_DIR", other.join(".git"))
        .output()
        .unwrap();
    assert!(installed.status.success(), "{}", stderr(&installed));
    assert!(work.join(".git/hooks/pre-commit").is_file());
    assert!(!other.join(".git/hooks/pre-commit").exists());
}
