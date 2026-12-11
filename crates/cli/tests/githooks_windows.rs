//! `codebase githooks` on Windows, where the dispatcher is run by the `sh` of git for Windows
//! (decision CB-178; CB-185). The tests of `githooks.rs` are Unix only; this one installs over an
//! existing hook, makes a real commit, and checks that Codebase's step and the existing hook both
//! run, and that a failing existing hook refuses the commit.

#![cfg(test)]
#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("githooks-windows")
        .join(name);
    drop(fs::remove_dir_all(&path));
    fs::create_dir_all(&path).unwrap();
    fs::canonicalize(path).unwrap()
}

/// A command run in `dir` with no `GIT_*` variable of the caller and no user configuration.
fn clean(mut command: Command, dir: &Path, path: &std::ffi::OsStr) -> Command {
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "NUL")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .env("PATH", path);
    command
}

fn git(dir: &Path, path: &std::ffi::OsStr, args: &[&str]) -> Output {
    let output = clean(Command::new("git"), dir, path)
        .args(args)
        .output()
        .unwrap();
    output
}

fn expect(output: &Output, what: &str) {
    assert!(
        output.status.success(),
        "{what}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A repository with a `pre-commit` hook that logs to `marker` and exits with `code`, then the
/// install of Codebase over it, and a commit with a stand-in `codebase` that logs to `log`.
fn commit_after_install(name: &str, code: i32) -> (Output, String, String) {
    let root = temp(name);
    let own: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    let binary = PathBuf::from(env!("CARGO_BIN_EXE_codebase"));
    let with_codebase = std::env::join_paths(
        std::iter::once(binary.parent().unwrap().to_path_buf()).chain(own.clone()),
    )
    .unwrap();
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    expect(&git(&work, &with_codebase, &["init", "-q"]), "init");
    expect(
        &git(
            &work,
            &with_codebase,
            &["commit", "-q", "--allow-empty", "-m", "chore: first"],
        ),
        "first commit",
    );
    let marker = root.join("marker");
    let hooks = work.join(".git").join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    fs::write(
        hooks.join("pre-commit"),
        format!(
            "#!/bin/sh\necho existing >> '{}'\nexit {code}\n",
            unix(&marker)
        ),
    )
    .unwrap();
    let installed = clean(Command::new(&binary), &work, &with_codebase)
        .args(["githooks", "install"])
        .output()
        .unwrap();
    expect(&installed, "install");
    // A stand-in `codebase` first on the PATH, as a script the shell of git runs by its name.
    let fake = root.join("fake-bin");
    fs::create_dir_all(&fake).unwrap();
    let log = root.join("log");
    fs::write(
        fake.join("codebase"),
        format!(
            "#!/bin/sh\necho \"codebase $*\" >> '{}'\nexit 0\n",
            unix(&log)
        ),
    )
    .unwrap();
    let path = std::env::join_paths(std::iter::once(fake).chain(own)).unwrap();
    let committed = clean(Command::new("git"), &work, &path)
        .args(["commit", "-q", "--allow-empty", "-m", "chore: second"])
        .output()
        .unwrap();
    (
        committed,
        fs::read_to_string(&log).unwrap_or_default(),
        fs::read_to_string(&marker).unwrap_or_default(),
    )
}

/// A path as the shell of git for Windows reads it: `C:\a\b` is `/c/a/b`.
fn unix(path: &Path) -> String {
    let text = path.display().to_string().replace('\\', "/");
    let text = text.strip_prefix("//?/").unwrap_or(&text).to_owned();
    match text.split_once(":/") {
        Some((drive, rest)) if drive.len() == 1 => {
            format!("/{}/{rest}", drive.to_ascii_lowercase())
        }
        _ => text,
    }
}

#[test]
fn an_install_over_an_existing_hook_runs_codebases_step_and_then_the_hook() {
    let (committed, log, marker) = commit_after_install("passes", 0);
    assert!(
        committed.status.success(),
        "{}{}",
        String::from_utf8_lossy(&committed.stdout),
        String::from_utf8_lossy(&committed.stderr)
    );
    assert!(log.contains("codebase githooks run pre-commit"), "{log}");
    assert!(marker.contains("existing"), "{marker}");
}

#[test]
fn a_failing_existing_hook_refuses_the_commit_and_codebases_step_ran() {
    let (committed, log, marker) = commit_after_install("fails", 1);
    assert!(!committed.status.success());
    assert!(log.contains("codebase githooks run pre-commit"), "{log}");
    assert!(marker.contains("existing"), "{marker}");
}
